#!/usr/bin/env bash
# Shared helper functions for HarmonyOS native build, packaging, and verification scripts.

harmony_resolve_cache_root() {
  if [ -z "${OPENLESS_CACHE_ROOT:-}" ]; then
    if [ -d /data-win/openless-cache ] && [ -w /data-win/openless-cache ]; then
      CACHE_ROOT=/data-win/openless-cache
    else
      CACHE_ROOT="${XDG_CACHE_HOME:-$HOME/.cache}/openless"
    fi
  else
    CACHE_ROOT="$OPENLESS_CACHE_ROOT"
  fi
  export OPENLESS_CACHE_ROOT="$CACHE_ROOT"
}

harmony_worktree_key() {
  local dir="$1"
  python3 - "$dir" << 'PY'
import hashlib, os, sys
canonical = os.path.realpath(sys.argv[1])
print(hashlib.sha256(canonical.encode('utf-8')).hexdigest()[:12])
PY
}

harmony_abspath() {
  local raw="$1"
  python3 - "$raw" << 'PY'
import os, sys
print(os.path.abspath(sys.argv[1]))
PY
}

harmony_validate_bool_flag() {
  local name="$1"
  local value="$2"
  case "$value" in
    0 | 1) ;;
    *)
      echo "error: $name must be 0 or 1, got '$value'" >&2
      return 1
      ;;
  esac
}

harmony_resolve_version() {
  local version_json="$1"
  local version_override="${2:-}"
  local code_override="${3:-}"
  [ -f "$version_json" ] || {
    echo "error: missing root version manifest at $version_json" >&2
    return 1
  }
  local resolved
  resolved="$(python3 - "$version_json" "$version_override" "$code_override" << 'PY'
import json, re, sys

manifest_path, ver_override, code_override = sys.argv[1:4]
with open(manifest_path, encoding='utf-8') as fh:
    data = json.load(fh)

raw_version = str(data.get('version', '')).strip()
base_version = re.sub(r'[-+].*$', '', raw_version)
if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)', base_version):
    sys.exit(f'error: invalid version in {manifest_path}: {raw_version!r}')

revision = data.get('revision')
if not isinstance(revision, int) or isinstance(revision, bool) or revision <= 0 or revision > 2147483647:
    sys.exit(f'error: invalid revision in {manifest_path}: {revision!r}')

version = ver_override.strip() if ver_override else base_version
if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)', version):
    sys.exit(f'error: HarmonyOS versionName must be X.Y.Z, got {version!r}')

code_str = code_override.strip() if code_override else str(revision)
if not re.fullmatch(r'[1-9]\d*', code_str):
    sys.exit(f'error: HarmonyOS versionCode must be a positive integer, got {code_str!r}')
code_int = int(code_str)
if code_int > 2147483647:
    sys.exit(f'error: HarmonyOS versionCode exceeds 2147483647, got {code_int}')

print(f'{version} {code_int}')
PY
  )" || return 1
  read -r VERSION VERSION_CODE <<< "$resolved"
}

harmony_resolve_channel_policy() {
  local channel="$1"
  local explicit_build_mode="${2:-}"

  CHANNEL="$channel"
  case "$channel" in
    none)
      BUILD_MODE="${explicit_build_mode:-debug}"
      case "$BUILD_MODE" in
        debug)
          PROBES_ALLOWED=1
          ;;
        release)
          PROBES_ALLOWED=0
          ;;
        *)
          echo "error: OPENLESS_HARMONY_BUILD_MODE must be debug or release, got '$BUILD_MODE'" >&2
          return 1
          ;;
      esac
      SIGN_PREFIX=""
      ASSEMBLE_APP=0
      ;;
    debug)
      if [ -n "$explicit_build_mode" ] && [ "$explicit_build_mode" != "debug" ]; then
        echo "error: channel 'debug' requires buildMode 'debug', got '$explicit_build_mode'" >&2
        return 1
      fi
      BUILD_MODE="debug"
      SIGN_PREFIX="debug"
      ASSEMBLE_APP=0
      PROBES_ALLOWED=1
      ;;
    test)
      if [ -n "$explicit_build_mode" ] && [ "$explicit_build_mode" != "release" ]; then
        echo "error: channel 'test' requires buildMode 'release', got '$explicit_build_mode'" >&2
        return 1
      fi
      BUILD_MODE="release"
      SIGN_PREFIX="test"
      ASSEMBLE_APP=1
      PROBES_ALLOWED=0
      ;;
    release)
      if [ -n "$explicit_build_mode" ] && [ "$explicit_build_mode" != "release" ]; then
        echo "error: channel 'release' requires buildMode 'release', got '$explicit_build_mode'" >&2
        return 1
      fi
      BUILD_MODE="release"
      SIGN_PREFIX="release"
      ASSEMBLE_APP=1
      PROBES_ALLOWED=0
      ;;
    *)
      echo "error: OPENLESS_HARMONY_CHANNEL must be none, debug, test, or release; got '$channel'" >&2
      return 1
      ;;
  esac
}

harmony_validate_output_root() {
  local output_root="$1"
  local harmony_root="$2"
  local web_dist="${3:-}"
  python3 - "$output_root" "$harmony_root" "$web_dist" << 'PY'
import os, sys
from pathlib import Path

output_arg, harmony_arg, web_arg = sys.argv[1:4]
if not output_arg or not output_arg.strip():
    sys.exit('error: OPENLESS_HARMONY_OUTPUT must not be empty')

output_path = Path(output_arg)
resolved_out = Path(os.path.realpath(output_arg))
if str(resolved_out) == os.sep:
    sys.exit('error: OPENLESS_HARMONY_OUTPUT must not be filesystem root /')
if output_path.exists() and not output_path.is_dir():
    sys.exit(f'error: OPENLESS_HARMONY_OUTPUT exists and is not a directory: {output_arg}')

resolved_harmony = Path(os.path.realpath(harmony_arg))
if resolved_out == resolved_harmony or resolved_harmony in resolved_out.parents:
    sys.exit(f'error: OPENLESS_HARMONY_OUTPUT must not be inside HarmonyOS source tree: {output_arg}')

if web_arg:
    resolved_web = Path(os.path.realpath(web_arg))
    if resolved_out == resolved_web or resolved_web in resolved_out.parents:
        sys.exit(f'error: OPENLESS_HARMONY_OUTPUT must not be inside OPENLESS_HARMONY_WEB_DIST: {output_arg}')
PY
}

harmony_write_sha256sums() {
  local target_dir="$1"
  shift
  python3 - "$target_dir" "$@" << 'PY'
import hashlib, sys
from pathlib import Path

target_dir = Path(sys.argv[1])
names = sys.argv[2:]
if not names:
    sys.exit('error: no files provided for SHA256SUMS')

lines = []
for name in names:
    file_path = target_dir / name
    if not file_path.is_file():
        sys.exit(f'error: cannot checksum missing file: {file_path}')
    h = hashlib.sha256()
    with file_path.open('rb') as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b''):
            h.update(chunk)
    lines.append(f'{h.hexdigest()}  ./{name}\n')

(target_dir / 'SHA256SUMS').write_text(''.join(lines), encoding='utf-8')
PY
}

harmony_atomic_deliver() {
  local stage_dir="$1"
  local dest_dir="$2"
  shift 2

  if [ "$#" -eq 0 ]; then
    echo "error: no artifacts specified for delivery" >&2
    return 1
  fi

  if [ -e "$dest_dir" ] && [ ! -d "$dest_dir" ]; then
    echo "error: delivery path exists and is not a directory: $dest_dir" >&2
    return 1
  fi

  mkdir -p "$dest_dir"

  # Two-phase targeted delivery: stage every file into unique temp siblings first so
  # any copy/space/permission failure leaves pre-existing artifacts completely untouched.
  local temp_paths=()
  local dest_paths=()
  local name=""
  local tmp_file=""
  local i=0

  cleanup_delivery_temps() {
    local t
    for t in ${temp_paths[@]+"${temp_paths[@]}"}; do
      rm -f "$t" 2> /dev/null || true
    done
  }

  for name in "$@"; do
    case "$name" in
      */* | '' | '.' | '..')
        cleanup_delivery_temps
        echo "error: unsafe delivery filename: '$name'" >&2
        return 1
        ;;
    esac
    if [ ! -f "$stage_dir/$name" ]; then
      cleanup_delivery_temps
      echo "error: staged deliverable missing: $stage_dir/$name" >&2
      return 1
    fi
    tmp_file="$(mktemp "$dest_dir/.openless-deliver-XXXXXX")" || {
      cleanup_delivery_temps
      return 1
    }
    temp_paths+=("$tmp_file")
    dest_paths+=("$dest_dir/$name")
    if ! cp "$stage_dir/$name" "$tmp_file" || ! chmod 0644 "$tmp_file"; then
      cleanup_delivery_temps
      echo "error: failed to stage deliverable '$name' into $dest_dir" >&2
      return 1
    fi
  done

  for ((i = 0; i < ${#temp_paths[@]}; i++)); do
    if ! mv -f "${temp_paths[$i]}" "${dest_paths[$i]}"; then
      cleanup_delivery_temps
      echo "error: failed to finalize deliverable '${dest_paths[$i]}'" >&2
      return 1
    fi
  done
}
