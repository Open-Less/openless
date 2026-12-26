#!/usr/bin/env bash
# Verify a HarmonyOS HAP or App Pack (.hap / .app):
#   verify-harmony-hap.sh <hap|app> [toolchain] [versionName] [versionCode] \
#     [--allow-unsigned] [--forbid-probes] [--channel <none|debug|test|release>] \
#     [--expected-build-mode <debug|release>]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

allow_unsigned=0
forbid_probes=0
channel=""
expected_build_mode=""
positional=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    --allow-unsigned)
      allow_unsigned=1
      shift
      ;;
    --forbid-probes)
      forbid_probes=1
      shift
      ;;
    --channel)
      [ "$#" -ge 2 ] || {
        echo "error: --channel requires a value" >&2
        exit 2
      }
      channel="$2"
      shift 2
      ;;
    --expected-build-mode)
      [ "$#" -ge 2 ] || {
        echo "error: --expected-build-mode requires a value" >&2
        exit 2
      }
      expected_build_mode="$2"
      shift 2
      ;;
    --*)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
    *)
      positional+=("$1")
      shift
      ;;
  esac
done

if [ "${#positional[@]}" -lt 1 ] || [ "${#positional[@]}" -gt 4 ]; then
  echo "usage: verify-harmony-hap.sh <hap|app> [toolchain] [versionName] [versionCode] [--allow-unsigned] [--forbid-probes] [--channel <none|debug|test|release>] [--expected-build-mode <debug|release>]" >&2
  exit 2
fi

if [ -n "$channel" ]; then
  case "$channel" in
    none | debug | test | release) ;;
    *)
      echo "error: --channel must be none, debug, test, or release; got '$channel'" >&2
      exit 2
      ;;
  esac
  if [ "$channel" = "release" ] || [ "$channel" = "test" ]; then
    forbid_probes=1
  fi
fi

if [ -n "$expected_build_mode" ]; then
  case "$expected_build_mode" in
    debug | release) ;;
    *)
      echo "error: --expected-build-mode must be debug or release; got '$expected_build_mode'" >&2
      exit 2
      ;;
  esac
  if [ "$expected_build_mode" = "release" ]; then
    forbid_probes=1
  fi
fi

artifact="${positional[0]}"
toolchain="${positional[1]:-${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}}"
version_name="${positional[2]:-}"
version_code="${positional[3]:-}"
expected_bundle="${OPENLESS_HARMONY_BUNDLE_NAME:-openless.hm.com}"

[ -f "$artifact" ] || {
  echo "error: missing package: $artifact" >&2
  exit 1
}

ext="${artifact##*.}"
case "$ext" in
  hap | app) ;;
  *)
    echo "error: unsupported HarmonyOS package extension (expected .hap or .app): $artifact" >&2
    exit 1
    ;;
esac

if [ "$ext" = "app" ]; then
  forbid_probes=1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

signature_target="$artifact"
hap_target="$artifact"
if [ "$ext" = "app" ]; then
  hap_target="$work/inner.hap"
fi

effective_forbid_probes="$(python3 - \
  "$artifact" "$ext" "$hap_target" "$expected_bundle" "$version_name" "$version_code" \
  "$channel" "$expected_build_mode" "$forbid_probes" << 'PY'
import json, posixpath, re, struct, sys, zipfile
from pathlib import Path

(
    artifact_arg,
    ext,
    hap_target_arg,
    want_bundle,
    want_name,
    want_code,
    channel,
    expected_build_mode,
    forbid_probes_arg,
) = sys.argv[1:10]

artifact = Path(artifact_arg)
hap_target = Path(hap_target_arg)
forbid_probes = forbid_probes_arg == '1'

def check_zip_integrity(path: Path, label: str) -> zipfile.ZipFile:
    try:
        zf = zipfile.ZipFile(path, 'r')
    except zipfile.BadZipFile as exc:
        sys.exit(f'error: {label} is not a valid zip archive: {exc}')
    bad_member = zf.testzip()
    if bad_member is not None:
        zf.close()
        sys.exit(f'error: {label} has corrupted zip member {bad_member!r}')
    return zf

pack_bundle = None
pack_ver_name = None
pack_ver_code = None

if ext == 'app':
    with check_zip_integrity(artifact, f'App Pack ({artifact.name})') as app_zip:
        names = app_zip.namelist()
        if 'pack.info' not in names:
            sys.exit(f'error: App Pack {artifact.name} is missing pack.info')
        try:
            pack_info = json.loads(app_zip.read('pack.info').decode('utf-8'))
        except Exception as exc:  # noqa: BLE001
            sys.exit(f'error: App Pack {artifact.name} has invalid pack.info: {exc}')
        summary_app = (pack_info.get('summary') or {}).get('app') or {}
        pack_bundle = str(summary_app.get('bundleName') or '')
        pack_ver = summary_app.get('version') or {}
        pack_ver_name = str(pack_ver.get('name') or '')
        pack_ver_code = str(pack_ver.get('code') or '')

        if want_bundle and pack_bundle != want_bundle:
            sys.exit(f'error: App Pack pack.info bundleName is {pack_bundle!r}, expected {want_bundle!r}')
        if want_name and pack_ver_name != want_name:
            sys.exit(f'error: App Pack pack.info version.name is {pack_ver_name!r}, expected {want_name!r}')
        if want_code and pack_ver_code != want_code:
            sys.exit(f'error: App Pack pack.info version.code is {pack_ver_code!r}, expected {want_code!r}')

        hap_entries = [n for n in names if n.endswith('.hap') and not n.endswith('/')]
        if len(hap_entries) != 1:
            sys.exit(f'error: App Pack {artifact.name} must contain exactly 1 .hap entry, found {len(hap_entries)}: {hap_entries}')
        inner_name = hap_entries[0]
        if '/' in inner_name or '..' in inner_name or inner_name.startswith('.'):
            sys.exit(f'error: App Pack contains unsafe inner HAP path: {inner_name!r}')
        hap_target.write_bytes(app_zip.read(inner_name))
        print(f'App Pack: {artifact} (inner {inner_name})', file=sys.stderr)

def check_elf_aarch64(raw: bytes, entry_name: str):
    if len(raw) < 20:
        sys.exit(f'error: {entry_name} is too small to be a valid ELF binary ({len(raw)} bytes)')
    if raw[:4] != b'\x7fELF':
        sys.exit(f'error: {entry_name} is not an ELF binary')
    ei_class, ei_data = raw[4], raw[5]
    if ei_class != 2 or ei_data != 1:
        sys.exit(f'error: {entry_name} must be 64-bit little-endian ELF (got class={ei_class}, data={ei_data})')
    e_machine = struct.unpack_from('<H', raw, 18)[0]
    if e_machine != 183:  # EM_AARCH64
        sys.exit(f'error: {entry_name} ELF e_machine is {e_machine}, expected 183 (EM_AARCH64)')

with check_zip_integrity(hap_target, f'HAP ({hap_target.name})') as hap_zip:
    infos = {info.filename: info for info in hap_zip.infolist() if not info.is_dir()}

    def require_non_empty(entry: str) -> bytes:
        info = infos.get(entry)
        if info is None:
            sys.exit(f'error: HAP is missing required entry {entry!r}')
        if info.file_size <= 0:
            sys.exit(f'error: HAP entry {entry!r} is empty')
        return hap_zip.read(entry)

    try:
        module_doc = json.loads(require_non_empty('module.json').decode('utf-8'))
    except Exception as exc:  # noqa: BLE001
        sys.exit(f'error: HAP module.json is invalid: {exc}')

    app = module_doc.get('app') or {}
    mod = module_doc.get('module') or {}

    actual_bundle = str(app.get('bundleName') or '')
    actual_name = str(app.get('versionName') or '')
    actual_code = app.get('versionCode')

    if want_bundle and actual_bundle != want_bundle:
        sys.exit(f'error: bundleName is {actual_bundle!r}, expected {want_bundle!r}')
    if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)', actual_name):
        sys.exit(f'error: invalid versionName in module.json: {actual_name!r}')
    if not isinstance(actual_code, int) or isinstance(actual_code, bool) or actual_code <= 0:
        sys.exit(f'error: invalid versionCode in module.json: {actual_code!r}')
    if want_name and actual_name != want_name:
        sys.exit(f'error: versionName is {actual_name!r}, expected {want_name!r}')
    if want_code and str(actual_code) != want_code:
        sys.exit(f'error: versionCode is {actual_code!r}, expected {want_code!r}')

    if pack_bundle is not None:
        if actual_bundle != pack_bundle or actual_name != pack_ver_name or str(actual_code) != pack_ver_code:
            sys.exit(
                'error: App Pack pack.info metadata does not match inner HAP module.json '
                f'(pack.info={pack_bundle} {pack_ver_name}/{pack_ver_code}, '
                f'module.json={actual_bundle} {actual_name}/{actual_code})'
            )

    if mod.get('name') != 'entry':
        sys.exit(f'error: module.name is {mod.get("name")!r}, expected "entry"')

    ability_names = {a.get('name') for a in (mod.get('abilities') or []) if isinstance(a, dict)}
    if 'EntryAbility' not in ability_names:
        sys.exit(f'error: module.json is missing EntryAbility (found: {sorted(x for x in ability_names if x)})')
    ext_names = {e.get('name') for e in (mod.get('extensionAbilities') or []) if isinstance(e, dict)}
    if 'OpenLessInputMethod' not in ext_names:
        sys.exit(f'error: module.json is missing OpenLessInputMethod IME extension (found: {sorted(x for x in ext_names if x)})')

    app_debug = app.get('debug')
    if expected_build_mode == 'release' and app_debug is not False:
        sys.exit(f'error: expected release buildMode (app.debug=false), got app.debug={app_debug!r}')
    if expected_build_mode == 'debug' and app_debug is not True:
        sys.exit(f'error: expected debug buildMode (app.debug=true), got app.debug={app_debug!r}')
    if (channel in ('release', 'test') or ext == 'app') and app_debug is True:
        sys.exit(f'error: {channel or "App Pack"} must not carry a debug HAP (app.debug=true)')
    if app_debug is False:
        forbid_probes = True

    check_elf_aarch64(require_non_empty('libs/arm64-v8a/libopenless_harmony.so'), 'libs/arm64-v8a/libopenless_harmony.so')
    check_elf_aarch64(require_non_empty('libs/arm64-v8a/libopenless_harmony_host.so'), 'libs/arm64-v8a/libopenless_harmony_host.so')

    rime_manifest_raw = require_non_empty('resources/rawfile/rime/manifest.json')
    require_non_empty('resources/rawfile/rime/openless-data-version.txt')
    try:
        rime_files = json.loads(rime_manifest_raw.decode('utf-8'))
    except Exception as exc:  # noqa: BLE001
        sys.exit(f'error: resources/rawfile/rime/manifest.json is invalid JSON: {exc}')
    if not isinstance(rime_files, list) or not rime_files:
        sys.exit('error: resources/rawfile/rime/manifest.json must be a non-empty list of data files')
    for entry in rime_files:
        if not isinstance(entry, str) or not entry or '/' in entry or '\\' in entry or entry in ('.', '..'):
            sys.exit(f'error: unsafe Rime manifest entry {entry!r}')
        require_non_empty(posixpath.join('resources/rawfile/rime', entry))

    print(
        f'HAP: {mod["name"]} bundleName={actual_bundle} versionName={actual_name} '
        f'versionCode={actual_code} debug={app_debug}',
        file=sys.stderr,
    )

print('1' if forbid_probes else '0')
PY
)"

WEB_VERIFY_FLAGS=()
if [ "$effective_forbid_probes" = "1" ]; then
  WEB_VERIFY_FLAGS+=(--forbid-probes)
fi
python3 "$SCRIPT_DIR/harmony-web-dist.py" validate-hap-web "$hap_target" ${WEB_VERIFY_FLAGS[@]+"${WEB_VERIFY_FLAGS[@]}"}

jar="$toolchain/sdk/default/openharmony/toolchains/lib/hap-sign-tool.jar"
if [ "$allow_unsigned" -eq 1 ]; then
  echo "signature check skipped (unsigned artifact)"
else
  [ -f "$jar" ] || {
    echo "error: missing hap-sign-tool.jar at $jar; cannot verify signed package $signature_target" >&2
    exit 1
  }
  command -v java > /dev/null 2>&1 || {
    echo "error: java not found on PATH; cannot verify signed package $signature_target" >&2
    exit 1
  }
  cert_out="$work/verify.cer"
  profile_out="$work/verify.p7b"
  if out="$(java -jar "$jar" verify-app -inFile "$signature_target" -outCertChain "$cert_out" -outProfile "$profile_out" 2>&1)"; then
    [ -s "$cert_out" ] || {
      echo "error: verify-app succeeded without emitting a non-empty certificate chain" >&2
      exit 1
    }
    [ -s "$profile_out" ] || {
      echo "error: verify-app succeeded without emitting a non-empty signing profile" >&2
      exit 1
    }
    python3 - "$profile_out" "$expected_bundle" "$channel" "$ext" << 'PY'
import json, shutil, subprocess, sys
from pathlib import Path

profile_path = Path(sys.argv[1])
expected_bundle = sys.argv[2]
channel = sys.argv[3]
ext = sys.argv[4]

raw = profile_path.read_bytes()
profile = None
try:
    profile = json.loads(raw.decode('utf-8'))
except Exception:  # noqa: BLE001
    if not shutil.which('openssl'):
        sys.exit('error: openssl is required to inspect DER CMS signing profile from verify-app')
    unwrapped = subprocess.run(
        ['openssl', 'cms', '-verify', '-noverify', '-inform', 'DER', '-in', str(profile_path)],
        capture_output=True,
    )
    if unwrapped.returncode != 0:
        sys.exit(f'error: failed to parse verified profile ({unwrapped.stderr.decode(errors="replace").strip()})')
    profile = json.loads(unwrapped.stdout.decode('utf-8'))

bundle_info = profile.get('bundle-info') or {}
signed_bundle = str(bundle_info.get('bundle-name') or '')
if expected_bundle and signed_bundle != expected_bundle:
    sys.exit(f'error: signed profile bundle-name is {signed_bundle!r}, expected {expected_bundle!r}')

profile_type = str(profile.get('type') or '')
if (channel in ('release', 'test') or ext == 'app') and profile_type != 'release':
    sys.exit(f'error: signed profile type is {profile_type!r}, expected "release" for {channel or ext}')
if channel == 'debug' and profile_type != 'debug':
    sys.exit(f'error: signed profile type is {profile_type!r}, expected "debug" for debug channel')
PY
    echo "signature verified"
  else
    echo "$out" >&2
    echo "error: HarmonyOS signature verification failed for $signature_target" >&2
    exit 1
  fi
fi

echo "verified $artifact"
