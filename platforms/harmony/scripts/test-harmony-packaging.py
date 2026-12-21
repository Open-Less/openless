#!/usr/bin/env python3
"""Executable fixture regression tests for HarmonyOS build, signing, packaging, and verification.

Runs on macOS and Linux using stdlib Python 3 + openssl (no HarmonyOS SDK or JDK required).
Verifies:
  - Fail-closed OPENLESS_HARMONY_WEB_DIST validation (no status-page fallback, no app/package.json)
  - Unique per-run temporary staging dirs & zero mutation of AppScope/app.json5 or user web dist
  - Channel/version output isolation & two-phase atomic delivery (no rm -rf on user output root)
  - Preservation of pre-existing deliverables on build/sign/verify failures
  - none/debug/test/release buildMode, .hap/.app packaging, single-sign guarantee, probe prohibition
  - Fail-closed signature verification when hap-sign-tool.jar or java is missing
  - Real OpenSSL CMS/X.509 signing profile checks via check-harmony-signing.sh
"""

import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
import zipfile

SCRIPTS_DIR = Path(__file__).resolve().parent
HARMONY_ROOT = SCRIPTS_DIR.parent
REPO_ROOT = HARMONY_ROOT.parent.parent
APP_JSON5 = HARMONY_ROOT / 'AppScope/app.json5'
VERSION_JSON = REPO_ROOT / 'version.json'


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def make_elf(e_machine: int = 183) -> bytes:
    """Minimal 64-byte ELF64 little-endian header (183 = EM_AARCH64, 62 = EM_X86_64)."""
    header = bytearray(64)
    header[0:4] = b'\x7fELF'
    header[4] = 2  # ELFCLASS64
    header[5] = 1  # ELFDATA2LSB
    header[6] = 1  # EV_CURRENT
    struct.pack_into('<HHI', header, 16, 3, e_machine, 1)  # ET_DYN, e_machine, EV_CURRENT
    return bytes(header) + b'openless-test-elf-payload'


def write_executable(path: Path, content: str):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding='utf-8')
    os.chmod(path, 0o755)


def make_web_dist(target: Path, *, index_html: str = None, extra_files: dict = None, readonly: bool = False):
    target.mkdir(parents=True, exist_ok=True)
    if index_html is None:
        index_html = """<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="UTF-8" />
    <title>OpenLess</title>
    <script src="./startup.js"></script>
    <script type="module" crossorigin src="./assets/index-abc12345.js"></script>
    <link rel="stylesheet" crossorigin href="./assets/index-abc12345.css" />
  </head>
  <body>
    <div id="root"></div>
  </body>
</html>
"""
    files = {
        'index.html': index_html,
        'startup.js': 'window.__openlessStartup = true;\n',
        'assets/index-abc12345.js': (
            '(function(){ if (window.OpenLessHarmonyApi) { '
            'window.OpenLessHarmonyApi.request("get_startup_snapshot", "{}"); } })();\n'
        ),
        'assets/index-abc12345.css': 'body { margin: 0; }\n',
    }
    if extra_files is not None:
        files = extra_files
    for rel, body in files.items():
        if body is None:
            continue
        p = target / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(body, bytes):
            p.write_bytes(body)
        else:
            p.write_text(body, encoding='utf-8')
    if readonly:
        for dirpath, _, filenames in os.walk(target):
            for name in filenames:
                os.chmod(Path(dirpath) / name, 0o444)
        for dirpath, _, _ in os.walk(target, topdown=False):
            os.chmod(dirpath, 0o555)


def chmod_writable_tree(path: Path):
    if not path.exists():
        return
    for dirpath, _, filenames in os.walk(path):
        os.chmod(dirpath, 0o755)
        for name in filenames:
            p = Path(dirpath) / name
            if not p.is_symlink():
                os.chmod(p, 0o644)


def make_signing_material(
    signing_dir: Path,
    prefix: str,
    *,
    bundle: str = 'openless.hm.com',
    profile_type: str = None,
    device_ids=('UDID-TEST-0001',),
    expired: bool = False,
    password: str = 'test-pass-123',
):
    signing_dir.mkdir(parents=True, exist_ok=True)
    if profile_type is None:
        profile_type = 'debug' if prefix == 'debug' else 'release'

    key_pem = signing_dir / f'.{prefix}.key.pem'
    cer_path = signing_dir / f'{prefix}.cer'
    p12_path = signing_dir / f'{prefix}.p12'
    p7b_path = signing_dir / f'{prefix}.p7b'
    prof_json = signing_dir / f'.{prefix}.profile.json'

    subprocess.run(
        ['openssl', 'ecparam', '-name', 'prime256v1', '-genkey', '-noout', '-out', str(key_pem)],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        [
            'openssl', 'req', '-new', '-x509',
            '-key', str(key_pem),
            '-out', str(cer_path),
            '-days', '30',
            '-subj', f'/CN=OpenLess-{prefix}',
        ],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        [
            'openssl', 'pkcs12', '-export',
            '-inkey', str(key_pem),
            '-in', str(cer_path),
            '-out', str(p12_path),
            '-passout', f'pass:{password}',
            '-name', f'harmony-{prefix}',
        ],
        check=True,
        capture_output=True,
    )

    now = int(time.time())
    if expired:
        not_before, not_after = now - 7200, now - 3600
    else:
        not_before, not_after = now - 3600, now + 86400 * 30

    cert_text = cer_path.read_text(encoding='utf-8')
    cert_field = 'development-certificate' if profile_type == 'debug' else 'distribution-certificate'
    profile_obj = {
        'version-name': '2.0.5',
        'type': profile_type,
        'validity': {'not-before': not_before, 'not-after': not_after},
        'bundle-info': {
            'bundle-name': bundle,
            cert_field: cert_text,
        },
    }
    if profile_type == 'debug':
        profile_obj['debug-info'] = {'device-ids': list(device_ids)}

    prof_json.write_text(json.dumps(profile_obj), encoding='utf-8')
    subprocess.run(
        [
            'openssl', 'cms', '-sign', '-nodetach',
            '-in', str(prof_json),
            '-signer', str(cer_path),
            '-inkey', str(key_pem),
            '-outform', 'DER',
            '-out', str(p7b_path),
        ],
        check=True,
        capture_output=True,
    )
    (signing_dir / 'keystore-password').write_text(password + '\n', encoding='utf-8')
    os.chmod(signing_dir / 'keystore-password', 0o600)


class FixtureEnv:
    def __init__(self, tmp: Path):
        self.tmp = tmp
        self.toolchain = tmp / 'toolchain'
        self.cache = tmp / 'cache'
        self.output = tmp / 'output'
        self.fake_bin = tmp / 'fake-bin'
        self.web_dist = tmp / 'web-dist'
        self.signing_debug = tmp / 'signing-debug'
        self.signing_release = tmp / 'signing-release'
        self.signing_test = tmp / 'signing-test'
        self.log_file = tmp / 'fixture-events.jsonl'
        self.fake_manifest = tmp / 'fake-Cargo.toml'
        self.fake_mobile_ime = tmp / 'fake-mobile-ime'
        self.fake_manifest.write_text('[workspace]\n', encoding='utf-8')
        self.fake_mobile_ime.mkdir(parents=True, exist_ok=True)
        (self.fake_mobile_ime / 'CMakeLists.txt').write_text('# stub\n', encoding='utf-8')

        self._setup_toolchain()
        self._setup_rime_cache()
        self._setup_fake_tools()
        make_web_dist(self.web_dist, readonly=True)
        make_signing_material(self.signing_debug, 'debug')
        make_signing_material(self.signing_release, 'release')
        make_signing_material(self.signing_test, 'test', profile_type='release')

    def _setup_toolchain(self):
        llvm_bin = self.toolchain / 'sdk/default/openharmony/native/llvm/bin'
        write_executable(llvm_bin / 'aarch64-unknown-linux-ohos-clang', '#!/usr/bin/env bash\nexit 0\n')
        write_executable(llvm_bin / 'llvm-ar', '#!/usr/bin/env bash\nexit 0\n')
        jar = self.toolchain / 'sdk/default/openharmony/toolchains/lib/hap-sign-tool.jar'
        jar.parent.mkdir(parents=True, exist_ok=True)
        jar.write_bytes(b'MOCK-HAP-SIGN-TOOL-JAR')

    def _setup_rime_cache(self):
        rime_lib = self.cache / 'mobile-rime/harmony/install/lib/librime.a'
        rime_lib.parent.mkdir(parents=True, exist_ok=True)
        rime_lib.write_bytes(b'!<arch>\n')
        rime_data = self.cache / 'mobile-rime/data'
        rime_data.mkdir(parents=True, exist_ok=True)
        (rime_data / 'openless-data-version.txt').write_text('ice-da1fbe60-v1\n', encoding='utf-8')
        (rime_data / 'pinyin_simp.schema.yaml').write_text('schema:\n  schema_id: pinyin_simp\n', encoding='utf-8')
        (rime_data / 'manifest.json').write_text(
            json.dumps(['openless-data-version.txt', 'pinyin_simp.schema.yaml']),
            encoding='utf-8',
        )

    def _setup_fake_tools(self):
        # 1. fake cargo
        write_executable(
            self.fake_bin / 'cargo',
            f"""#!{sys.executable}
import os, struct, sys
from pathlib import Path
target_dir = Path(os.environ['CARGO_TARGET_DIR'])
out = target_dir / 'aarch64-unknown-linux-ohos/release/libopenless_harmony_host.so'
out.parent.mkdir(parents=True, exist_ok=True)
hdr = bytearray(64)
hdr[0:4] = b'\\x7fELF'
hdr[4], hdr[5], hdr[6] = 2, 1, 1
struct.pack_into('<HHI', hdr, 16, 3, 183, 1)
out.write_bytes(bytes(hdr) + b'rust-host-lib')
""",
        )

        # 2. fake ohpm
        write_executable(
            self.fake_bin / 'ohpm',
            f"""#!{sys.executable}
import json, os, sys
log = os.environ.get('FIXTURE_LOG')
if log:
    with open(log, 'a', encoding='utf-8') as fh:
        fh.write(json.dumps({{'tool': 'ohpm', 'cwd': os.getcwd(), 'args': sys.argv[1:]}}) + '\\n')
""",
        )

        # 3. fake hvigorw
        write_executable(
            self.fake_bin / 'hvigorw',
            f"""#!{sys.executable}
import json, os, re, struct, sys, zipfile
from pathlib import Path

args = sys.argv[1:]
cwd = Path.cwd()
log = os.environ.get('FIXTURE_LOG')

build_mode = 'debug'
for i, a in enumerate(args):
    if a == '-p' and i + 1 < len(args) and args[i + 1].startswith('buildMode='):
        build_mode = args[i + 1].split('=', 1)[1]
task = 'assembleApp' if 'assembleApp' in args else 'assembleHap'

if log:
    with open(log, 'a', encoding='utf-8') as fh:
        fh.write(json.dumps({{'tool': 'hvigorw', 'task': task, 'buildMode': build_mode, 'cwd': str(cwd)}}) + '\\n')

if os.environ.get('FAKE_HVIGOR_FAIL') == '1':
    sys.exit('simulated hvigor build failure')

app_json5 = (cwd / 'AppScope/app.json5').read_text(encoding='utf-8')
bundle = re.search(r'"bundleName"\\s*:\\s*"([^"]+)"', app_json5).group(1)
ver_name = re.search(r'"versionName"\\s*:\\s*"([^"]+)"', app_json5).group(1)
ver_code = int(re.search(r'"versionCode"\\s*:\\s*(\\d+)', app_json5).group(1))
if os.environ.get('FAKE_HVIGOR_BAD_VERSION') == '1':
    ver_name = '9.9.9'

mod_json5 = json.loads((cwd / 'entry/src/main/module.json5').read_text(encoding='utf-8'))

def make_elf(e_machine=183):
    h = bytearray(64)
    h[0:4] = b'\\x7fELF'
    h[4], h[5], h[6] = 2, 1, 1
    struct.pack_into('<HHI', h, 16, 3, e_machine, 1)
    return bytes(h) + b'native-so'

def build_hap(out_path: Path):
    out_path.parent.mkdir(parents=True, exist_ok=True)
    compiled_module = {{
        'app': {{
            'bundleName': bundle,
            'vendor': 'OpenLess',
            'versionName': ver_name,
            'versionCode': ver_code,
            'debug': build_mode == 'debug',
        }},
        'module': mod_json5['module'],
    }}
    rust_so = (cwd / 'entry/src/main/libs/arm64-v8a/libopenless_harmony_host.so').read_bytes()
    with zipfile.ZipFile(out_path, 'w', compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr('module.json', json.dumps(compiled_module))
        zf.writestr('libs/arm64-v8a/libopenless_harmony.so', make_elf(183))
        zf.writestr('libs/arm64-v8a/libopenless_harmony_host.so', rust_so)
        rawfile_root = cwd / 'entry/src/main/resources/rawfile'
        for p in sorted(rawfile_root.rglob('*')):
            if p.is_file():
                rel = p.relative_to(cwd / 'entry/src/main').as_posix()
                zf.write(p, rel)

hap_dir = cwd / 'entry/build/default/outputs/default'
hap_path = hap_dir / 'entry-default-unsigned.hap'
if task == 'assembleHap':
    build_hap(hap_path)
elif task == 'assembleApp':
    if not hap_path.is_file():
        build_hap(hap_path)
    app_dir = cwd / 'build/outputs/default'
    app_dir.mkdir(parents=True, exist_ok=True)
    app_path = app_dir / 'openless-default-unsigned.app'
    pack_info = {{
        'summary': {{
            'app': {{
                'bundleName': bundle,
                'version': {{'code': ver_code, 'name': ver_name}},
            }},
        }},
        'packages': [{{'name': 'entry-default-unsigned', 'moduleType': 'entry'}}],
    }}
    with zipfile.ZipFile(app_path, 'w', compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr('pack.info', json.dumps(pack_info))
        zf.write(hap_path, 'entry-default-unsigned.hap')
""",
        )

        # 4. fake keytool backed by real openssl pkcs12
        write_executable(
            self.fake_bin / 'keytool',
            f"""#!{sys.executable}
import subprocess, sys

args = sys.argv[1:]
cmd = args[0] if args else ''
opts = {{}}
i = 1
while i < len(args):
    if args[i].startswith('-') and i + 1 < len(args) and not args[i + 1].startswith('-'):
        opts[args[i]] = args[i + 1]
        i += 2
    else:
        opts[args[i]] = True
        i += 1

ks = opts.get('-keystore', '')
pw = opts.get('-storepass', '')

if cmd == '-list':
    res = subprocess.run(
        ['openssl', 'pkcs12', '-in', ks, '-passin', f'pass:{{pw}}', '-clcerts', '-nokeys'],
        capture_output=True, text=True,
    )
    if res.returncode != 0:
        sys.stderr.write(res.stderr or 'keystore password failed\\n')
        sys.exit(1)
    alias = ''
    for line in res.stdout.splitlines():
        if 'friendlyName:' in line:
            alias = line.split('friendlyName:', 1)[1].strip()
            break
    if alias:
        print(f'{{alias}}, Dec 21, 2026, PrivateKeyEntry,')
elif cmd == '-exportcert':
    res = subprocess.run(
        ['openssl', 'pkcs12', '-in', ks, '-passin', f'pass:{{pw}}', '-clcerts', '-nokeys'],
        capture_output=True, text=True,
    )
    if res.returncode != 0:
        sys.stderr.write(res.stderr)
        sys.exit(1)
    out = []
    inside = False
    for line in res.stdout.splitlines(True):
        if '-----BEGIN CERTIFICATE-----' in line:
            inside = True
        if inside:
            out.append(line)
        if '-----END CERTIFICATE-----' in line:
            break
    sys.stdout.write(''.join(out))
else:
    sys.exit(f'unsupported mock keytool cmd: {{cmd}}')
""",
        )

        # 5. fake java implementing hap-sign-tool.jar sign-app and verify-app
        write_executable(
            self.fake_bin / 'java',
            f"""#!{sys.executable}
import base64, hashlib, json, os, shutil, sys, zipfile
from pathlib import Path

args = sys.argv[1:]
if len(args) < 3 or args[0] != '-jar':
    sys.exit('mock java expects -jar <jar> <subcmd> ...')
jar = Path(args[1])
if not jar.is_file():
    sys.exit(f'missing jar {{jar}}')
subcmd = args[2]
opts = {{}}
i = 3
while i < len(args):
    if args[i].startswith('-') and i + 1 < len(args):
        opts[args[i]] = args[i + 1]
        i += 2
    else:
        i += 1

log = os.environ.get('FIXTURE_LOG')
if log:
    with open(log, 'a', encoding='utf-8') as fh:
        fh.write(json.dumps({{
            'tool': 'java-hap-sign-tool',
            'subcmd': subcmd,
            'inFile': opts.get('-inFile'),
            'outFile': opts.get('-outFile'),
            'keyAlias': opts.get('-keyAlias'),
        }}) + '\\n')

def content_digest(zip_path: Path) -> str:
    h = hashlib.sha256()
    with zipfile.ZipFile(zip_path, 'r') as zf:
        for name in sorted(zf.namelist()):
            h.update(name.encode('utf-8'))
            h.update(zf.read(name))
    return h.hexdigest()

if subcmd == 'sign-app':
    if os.environ.get('FAKE_JAVA_FAIL_SIGN') == '1':
        sys.exit('simulated sign-app failure')
    src = Path(opts['-inFile'])
    dst = Path(opts['-outFile'])
    cer_bytes = Path(opts['-appCertFile']).read_bytes()
    p7b_bytes = Path(opts['-profileFile']).read_bytes()
    shutil.copyfile(src, dst)
    sig_meta = {{
        'digest': content_digest(dst),
        'cer_b64': base64.b64encode(cer_bytes).decode('ascii'),
        'p7b_b64': base64.b64encode(p7b_bytes).decode('ascii'),
        'keyAlias': opts.get('-keyAlias', ''),
    }}
    with zipfile.ZipFile(dst, 'a') as zf:
        zf.comment = b'OPENLESS_MOCK_SIG:' + json.dumps(sig_meta).encode('utf-8')
    print('mock sign-app ok')
elif subcmd == 'verify-app':
    if os.environ.get('FAKE_JAVA_FAIL_VERIFY') == '1':
        sys.exit('simulated verify-app failure')
    src = Path(opts['-inFile'])
    with zipfile.ZipFile(src, 'r') as zf:
        comment = zf.comment
    if not comment.startswith(b'OPENLESS_MOCK_SIG:'):
        sys.exit('package is not signed')
    sig_meta = json.loads(comment[len(b'OPENLESS_MOCK_SIG:'):].decode('utf-8'))
    if sig_meta['digest'] != content_digest(src):
        sys.exit('signature digest mismatch (tampered package)')
    Path(opts['-outCertChain']).write_bytes(base64.b64decode(sig_meta['cer_b64']))
    Path(opts['-outProfile']).write_bytes(base64.b64decode(sig_meta['p7b_b64']))
    print('mock verify-app ok')
else:
    sys.exit(f'unknown hap-sign-tool subcmd: {{subcmd}}')
""",
        )

    def base_env(self, extra=None):
        env = os.environ.copy()
        # Put fake_bin FIRST, keep real system PATH (including /opt/homebrew/bin for openssl).
        env['PATH'] = f'{self.fake_bin}:{env.get("PATH", "")}'
        env['OPENLESS_HARMONY_TOOLCHAIN'] = str(self.toolchain)
        env['OPENLESS_CACHE_ROOT'] = str(self.cache)
        env['OPENLESS_HARMONY_OUTPUT'] = str(self.output)
        env['OPENLESS_HARMONY_WEB_DIST'] = str(self.web_dist)
        env['OPENLESS_HARMONY_CARGO_MANIFEST'] = str(self.fake_manifest)
        env['OPENLESS_MOBILE_IME_DIR'] = str(self.fake_mobile_ime)
        env['FIXTURE_LOG'] = str(self.log_file)
        for key in (
            'OPENLESS_HARMONY_CHANNEL',
            'OPENLESS_HARMONY_BUILD_MODE',
            'OPENLESS_HARMONY_SIGNING_DIR',
            'OPENLESS_HARMONY_STARTUP_PROBES',
            'OPENLESS_HARMONY_CLIPBOARD_ACCESS',
            'OPENLESS_HARMONY_VERSION',
            'OPENLESS_HARMONY_VERSION_CODE',
            'OPENLESS_HARMONY_HANDOFF_DIR',
            'OPENLESS_HARMONY_ASSEMBLE_APP',
            'HVIGOR_JS',
            'CARGO_TARGET_DIR',
            'FAKE_HVIGOR_FAIL',
            'FAKE_HVIGOR_BAD_VERSION',
            'FAKE_JAVA_FAIL_SIGN',
            'FAKE_JAVA_FAIL_VERIFY',
        ):
            env.pop(key, None)
        if extra:
            for k, v in extra.items():
                if v is None:
                    env.pop(k, None)
                else:
                    env[k] = str(v)
        return env

    def read_events(self):
        if not self.log_file.exists():
            return []
        return [json.loads(line) for line in self.log_file.read_text(encoding='utf-8').splitlines() if line.strip()]

    def clear_events(self):
        if self.log_file.exists():
            self.log_file.unlink()


def run_cmd(cmd, env=None):
    return subprocess.run(cmd, env=env, capture_output=True, text=True)


def assert_fails(res, expected_substr, context):
    assert res.returncode != 0, f'{context}: expected non-zero exit, got 0\nstdout={res.stdout}\nstderr={res.stderr}'
    combined = res.stdout + '\n' + res.stderr
    assert expected_substr in combined, (
        f'{context}: expected {expected_substr!r} in output\nstdout={res.stdout}\nstderr={res.stderr}'
    )


def assert_ok(res, context):
    assert res.returncode == 0, f'{context}: failed with rc={res.returncode}\nstdout={res.stdout}\nstderr={res.stderr}'


def verify_sha256sums_file(directory: Path, expected_names: set):
    sums_path = directory / 'SHA256SUMS'
    assert sums_path.is_file(), f'missing SHA256SUMS in {directory}'
    seen = set()
    for line in sums_path.read_text(encoding='utf-8').splitlines():
        if not line.strip():
            continue
        digest, rel = line.split('  ', 1)
        assert rel.startswith('./'), f'bad SHA256SUMS path {rel!r}'
        name = rel[2:]
        assert sha256_file(directory / name) == digest, f'checksum mismatch for {name}'
        seen.add(name)
    assert seen == expected_names, f'SHA256SUMS names {seen} != expected {expected_names}'


def read_root_version():
    data = json.loads(VERSION_JSON.read_text(encoding='utf-8'))
    ver = data['version'].split('-', 1)[0].split('+', 1)[0]
    rev = str(data['revision'])
    return ver, rev


def run_all_tests():
    app_json5_before = sha256_file(APP_JSON5)
    ver_name, ver_code = read_root_version()
    ver_slug = f'{ver_name}-{ver_code}'

    with tempfile.TemporaryDirectory(prefix='openless-harmony-test-') as td:
        tmp = Path(td)
        try:
            fx = FixtureEnv(tmp)

            # 1. Missing or invalid OPENLESS_HARMONY_WEB_DIST must fail closed
            print('1. Testing OPENLESS_HARMONY_WEB_DIST fail-closed checks...')
            for script in ('build-harmony-frontend.sh', 'package-harmony-hap.sh'):
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / script)],
                    env=fx.base_env({'OPENLESS_HARMONY_WEB_DIST': None, 'OPENLESS_HARMONY_CHANNEL': 'none'}),
                )
                assert_fails(res, 'OPENLESS_HARMONY_WEB_DIST is required', f'{script} missing web dist')

            bad_cases = [
                (
                    'status-page-inline',
                    {
                        'index.html': '<!doctype html><html><body><main id="root"><h1>OpenLess HarmonyOS Native Host</h1></main><script>window.OpenLessHarmonyApi.request("get_harmony_status","{}")</script></body></html>',
                    },
                    'placeholder/status-page',
                ),
                (
                    'inline-only-no-external-js',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script>window.OpenLessHarmonyApi.request("x","{}")</script></body></html>',
                    },
                    'no real local application JavaScript bundle',
                ),
                (
                    'missing-js-file',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="./assets/missing.js"></script></body></html>',
                    },
                    'missing script',
                ),
                (
                    'missing-css-file',
                    {
                        'index.html': '<!doctype html><html><head><link rel="stylesheet" href="./assets/missing.css"></head><body><div id="root"></div><script src="./assets/app.js"></script></body></html>',
                        'assets/app.js': 'window.OpenLessHarmonyApi.invoke("a","{}");',
                    },
                    'missing asset',
                ),
                (
                    'empty-js-file',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="./assets/app.js"></script></body></html>',
                        'assets/app.js': '   // comment only\n',
                    },
                    'no executable JavaScript',
                ),
                (
                    'root-absolute-src',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="/assets/app.js"></script></body></html>',
                        'assets/app.js': 'window.OpenLessHarmonyApi.invoke("a","{}");',
                    },
                    'root-absolute path',
                ),
                (
                    'remote-script-src',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="https://evil.example/app.js"></script></body></html>',
                    },
                    'non-local URL',
                ),
                (
                    'path-traversal-src',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="../outside.js"></script></body></html>',
                    },
                    'escapes web root',
                ),
                (
                    'startup-only-no-app-bundle',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="./startup.js"></script></body></html>',
                        'startup.js': 'window.__openlessStartup = true;\n',
                    },
                    'no real local application JavaScript bundle',
                ),
                (
                    'desktop-only-no-harmony-bridge',
                    {
                        'index.html': '<!doctype html><html><body><div id="root"></div><script src="./assets/index-111.js"></script></body></html>',
                        'assets/index-111.js': 'console.log("desktop bundle");\n',
                    },
                    'OpenLessHarmonyApi',
                ),
                (
                    'missing-root-mount',
                    {
                        'index.html': '<!doctype html><html><body><div id="other"></div><script src="./assets/index-111.js"></script></body></html>',
                        'assets/index-111.js': 'window.OpenLessHarmonyApi.invoke("a","{}");\n',
                    },
                    'id="root"',
                ),
                (
                    'modulepreload-rejected',
                    {
                        'index.html': '<!doctype html><html><head><link rel="modulepreload" href="./assets/chunk.js"></head><body><div id="root"></div><script src="./assets/index-111.js"></script></body></html>',
                        'assets/chunk.js': 'export const x = 1;\n',
                        'assets/index-111.js': 'window.OpenLessHarmonyApi.invoke("a","{}");\n',
                    },
                    'modulepreload',
                ),
            ]
            for name, files, expected_err in bad_cases:
                bad_dir = tmp / 'bad-web' / name
                make_web_dist(bad_dir, extra_files=files)
                res = run_cmd(['python3', str(SCRIPTS_DIR / 'harmony-web-dist.py'), 'validate-dist', str(bad_dir)])
                assert_fails(res, expected_err, f'bad web dist {name}')

            # Escaping symlink check
            escape_target = tmp / 'outside-secret.js'
            escape_target.write_text('window.OpenLessHarmonyApi.invoke("a","{}");\n', encoding='utf-8')
            sym_dir = tmp / 'bad-web' / 'escaping-symlink'
            make_web_dist(sym_dir)
            (sym_dir / 'assets/link.js').symlink_to(escape_target)
            res = run_cmd(['python3', str(SCRIPTS_DIR / 'harmony-web-dist.py'), 'validate-dist', str(sym_dir)])
            assert_fails(res, 'symlink escaping root', 'escaping symlink in web dist')

            # Pre-baked probes in web dist rejected when --forbid-probes
            probe_dir = tmp / 'bad-web' / 'prebaked-probes'
            make_web_dist(
                probe_dir,
                index_html=(
                    '<!doctype html><html><body><div id="root"></div>'
                    '<script src="./assets/index-abc12345.js"></script>'
                    '<script>console.info("[OpenLess System Probe]");</script></body></html>'
                ),
            )
            res = run_cmd(['python3', str(SCRIPTS_DIR / 'harmony-web-dist.py'), 'validate-dist', str(probe_dir), '--forbid-probes'])
            assert_fails(res, 'forbidden startup probe', 'prebaked probes with --forbid-probes')

            # Sentinel file in output root to ensure NO rm -rf "$OUTPUT" ever happens
            fx.output.mkdir(parents=True, exist_ok=True)
            sentinel = fx.output / 'user-unrelated.txt'
            sentinel.write_text('must survive all builds\n', encoding='utf-8')

            # 2. channel=none (unsigned only, debug mode, never signs even when signing dir has debug.*)
            print('2. Testing channel=none (unsigned, isolated, no stealth signing)...')
            fx.clear_events()
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'none',
                    'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_debug),
                }),
            )
            assert_ok(res, 'package channel=none')
            none_dir = fx.output / 'none' / ver_slug
            assert (none_dir / 'OpenLess_harmony_arm64.hap').is_file()
            assert not (none_dir / 'OpenLess_harmony_arm64-signed.hap').exists()
            assert not (none_dir / 'OpenLess_harmony_arm64-signed.app').exists()
            verify_sha256sums_file(none_dir, {'OpenLess_harmony_arm64.hap'})
            events = fx.read_events()
            hv_events = [e for e in events if e['tool'] == 'hvigorw']
            assert len(hv_events) == 1 and hv_events[0]['task'] == 'assembleHap' and hv_events[0]['buildMode'] == 'debug', hv_events
            sign_events = [e for e in events if e['tool'] == 'java-hap-sign-tool' and e['subcmd'] == 'sign-app']
            assert len(sign_events) == 0, f'channel=none must never sign, got {sign_events}'
            none_stage_cwd = hv_events[0]['cwd']
            assert not Path(none_stage_cwd).exists(), f'staging dir should be cleaned up: {none_stage_cwd}'
            assert sentinel.read_text(encoding='utf-8') == 'must survive all builds\n'

            # channel=none with release buildMode rejects probes
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'none',
                    'OPENLESS_HARMONY_BUILD_MODE': 'release',
                    'OPENLESS_HARMONY_STARTUP_PROBES': '1',
                }),
            )
            assert_fails(res, 'OPENLESS_HARMONY_STARTUP_PROBES=1 is forbidden', 'none+release+probes')

            # 3. channel=debug (debug buildMode, single-sign HAP, no .app, probes allowed)
            print('3. Testing channel=debug (single sign, no .app, probes allowed)...')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'debug',
                    'OPENLESS_HARMONY_BUILD_MODE': 'release',
                    'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_debug),
                }),
            )
            assert_fails(res, "requires buildMode 'debug'", 'debug channel rejects release buildMode')

            fx.clear_events()
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'debug',
                    'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_debug),
                    'OPENLESS_HARMONY_STARTUP_PROBES': '1',
                }),
            )
            assert_ok(res, 'package channel=debug with probes')
            debug_dir = fx.output / 'debug' / ver_slug
            assert (debug_dir / 'OpenLess_harmony_arm64.hap').is_file()
            assert (debug_dir / 'OpenLess_harmony_arm64-signed.hap').is_file()
            assert not (debug_dir / 'OpenLess_harmony_arm64-signed.app').exists()
            verify_sha256sums_file(debug_dir, {'OpenLess_harmony_arm64.hap', 'OpenLess_harmony_arm64-signed.hap'})
            events = fx.read_events()
            hv_events = [e for e in events if e['tool'] == 'hvigorw']
            assert len(hv_events) == 1 and hv_events[0]['task'] == 'assembleHap' and hv_events[0]['buildMode'] == 'debug', hv_events
            sign_events = [e for e in events if e['tool'] == 'java-hap-sign-tool' and e['subcmd'] == 'sign-app']
            assert len(sign_events) == 1, f'debug must sign HAP exactly once, got {len(sign_events)}: {sign_events}'
            assert hv_events[0]['cwd'] != none_stage_cwd, 'each run must use a unique staging dir'
            # Confirm probes were injected into debug HAP and rejected if verified with --forbid-probes
            with zipfile.ZipFile(debug_dir / 'OpenLess_harmony_arm64-signed.hap', 'r') as zf:
                assert '[OpenLess System Probe]' in zf.read('resources/rawfile/web/index.html').decode('utf-8')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(debug_dir / 'OpenLess_harmony_arm64-signed.hap'), str(fx.toolchain), ver_name, ver_code, '--forbid-probes'],
                env=fx.base_env(),
            )
            assert_fails(res, 'forbidden startup probe', 'debug HAP with probes rejected when --forbid-probes')
            # Confirm previous none/ build still exists
            assert (none_dir / 'OpenLess_harmony_arm64.hap').is_file()

            # 4. channel=test and channel=release (release buildMode, HAP + .app, single-sign each, probes forbidden)
            print('4. Testing channel=test and channel=release (.hap + .app, single-sign, probes forbidden)...')
            for ch, sdir in (('test', fx.signing_test), ('release', fx.signing_release)):
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                    env=fx.base_env({
                        'OPENLESS_HARMONY_CHANNEL': ch,
                        'OPENLESS_HARMONY_SIGNING_DIR': str(sdir),
                        'OPENLESS_HARMONY_STARTUP_PROBES': '1',
                    }),
                )
                assert_fails(res, 'OPENLESS_HARMONY_STARTUP_PROBES=1 is forbidden', f'{ch} forbids probes')

                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                    env=fx.base_env({
                        'OPENLESS_HARMONY_CHANNEL': ch,
                        'OPENLESS_HARMONY_BUILD_MODE': 'debug',
                        'OPENLESS_HARMONY_SIGNING_DIR': str(sdir),
                    }),
                )
                assert_fails(res, "requires buildMode 'release'", f'{ch} rejects debug buildMode')

                fx.clear_events()
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                    env=fx.base_env({
                        'OPENLESS_HARMONY_CHANNEL': ch,
                        'OPENLESS_HARMONY_SIGNING_DIR': str(sdir),
                    }),
                )
                assert_ok(res, f'package channel={ch}')
                ch_dir = fx.output / ch / ver_slug
                assert (ch_dir / 'OpenLess_harmony_arm64.hap').is_file()
                assert (ch_dir / 'OpenLess_harmony_arm64-signed.hap').is_file()
                assert (ch_dir / 'OpenLess_harmony_arm64-signed.app').is_file()
                verify_sha256sums_file(
                    ch_dir,
                    {'OpenLess_harmony_arm64.hap', 'OpenLess_harmony_arm64-signed.hap', 'OpenLess_harmony_arm64-signed.app'},
                )
                events = fx.read_events()
                hv_events = [e for e in events if e['tool'] == 'hvigorw']
                assert [e['task'] for e in hv_events] == ['assembleHap', 'assembleApp'], hv_events
                assert all(e['buildMode'] == 'release' for e in hv_events), hv_events
                sign_events = [e for e in events if e['tool'] == 'java-hap-sign-tool' and e['subcmd'] == 'sign-app']
                assert len(sign_events) == 2, f'{ch} must sign HAP once and .app once (2 total), got {sign_events}'
                # Verify no probes in packaged HTML and no type="module"
                with zipfile.ZipFile(ch_dir / 'OpenLess_harmony_arm64-signed.hap', 'r') as zf:
                    html = zf.read('resources/rawfile/web/index.html').decode('utf-8')
                    assert '[OpenLess System Probe]' not in html
                    assert 'type="module"' not in html
                    assert '<script defer src="./assets/index-abc12345.js">' in html
                    assert 'defer defer' not in html

            # 5. Version isolation + staging-only version stamping
            print('5. Testing version isolation and zero mutation of AppScope/app.json5...')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'release',
                    'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_release),
                    'OPENLESS_HARMONY_VERSION': '2.1.0',
                    'OPENLESS_HARMONY_VERSION_CODE': '300',
                }),
            )
            assert_ok(res, 'package release 2.1.0-300')
            rel_old = fx.output / 'release' / ver_slug
            rel_new = fx.output / 'release' / '2.1.0-300'
            assert (rel_old / 'OpenLess_harmony_arm64-signed.app').is_file()
            assert (rel_new / 'OpenLess_harmony_arm64-signed.app').is_file()
            assert sha256_file(APP_JSON5) == app_json5_before, 'AppScope/app.json5 must NEVER be modified!'

            # 6. verify-harmony-hap.sh fail-closed when signing tool / java missing or tampered
            print('6. Testing verify-harmony-hap.sh fail-closed tool & signature checks...')
            signed_hap = rel_old / 'OpenLess_harmony_arm64-signed.hap'
            signed_app = rel_old / 'OpenLess_harmony_arm64-signed.app'
            unsigned_hap = rel_old / 'OpenLess_harmony_arm64.hap'

            for target_pkg in (signed_hap, signed_app):
                # Missing hap-sign-tool.jar -> MUST FAIL
                empty_tc = tmp / 'empty-toolchain'
                empty_tc.mkdir(exist_ok=True)
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(target_pkg), str(empty_tc), ver_name, ver_code],
                    env=fx.base_env(),
                )
                assert_fails(res, 'missing hap-sign-tool.jar', f'missing jar on {target_pkg.name}')

                # Missing java on PATH -> MUST FAIL
                no_java_bin = tmp / 'no-java-bin'
                no_java_bin.mkdir(exist_ok=True)
                for tool in ('bash', 'dirname', 'python3', 'mktemp', 'rm', 'openssl'):
                    p = shutil.which(tool)
                    if p and not (no_java_bin / tool).exists():
                        (no_java_bin / tool).symlink_to(p)
                no_java_env = fx.base_env()
                no_java_env['PATH'] = str(no_java_bin)
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(target_pkg), str(fx.toolchain), ver_name, ver_code],
                    env=no_java_env,
                )
                assert_fails(res, 'java not found', f'missing java on {target_pkg.name}')

                # Confirm no stray .cer/.p7b leaked next to artifact
                assert not Path(str(target_pkg) + '.cer').exists()
                assert not Path(str(target_pkg) + '.p7b').exists()

            # Unsigned HAP without --allow-unsigned -> MUST FAIL
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(unsigned_hap), str(fx.toolchain), ver_name, ver_code],
                env=fx.base_env(),
            )
            assert_fails(res, 'signature verification failed', 'unsigned HAP without --allow-unsigned')

            # Tampered signed HAP -> MUST FAIL
            tampered_hap = tmp / 'tampered.hap'
            shutil.copyfile(signed_hap, tampered_hap)
            with zipfile.ZipFile(tampered_hap, 'a') as zf:
                zf.writestr('extra-tamper.txt', 'bad')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(tampered_hap), str(fx.toolchain), ver_name, ver_code],
                env=fx.base_env(),
            )
            assert_fails(res, 'signature verification failed', 'tampered signed HAP')

            # 7. verify-harmony-hap.sh rejects bad HAP and .app payloads
            print('7. Testing verify-harmony-hap.sh payload rejection cases...')
            def clone_hap_with(mod_fn, name):
                out = tmp / f'{name}.hap'
                with zipfile.ZipFile(unsigned_hap, 'r') as zin, zipfile.ZipFile(out, 'w') as zout:
                    entries = {n: zin.read(n) for n in zin.namelist()}
                    mod_fn(entries)
                    for k, v in entries.items():
                        zout.writestr(k, v)
                return out

            # 7a. Fake status page inside HAP
            status_hap = clone_hap_with(
                lambda e: (
                    e.__setitem__('resources/rawfile/web/index.html', b'<html><body><div id="root"><h1>OpenLess HarmonyOS Native Host</h1></div></body></html>'),
                    e.pop('resources/rawfile/web/assets/index-abc12345.js', None),
                ),
                'status-page',
            )
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(status_hap), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'placeholder/status-page', 'status-page HAP rejected')

            # 7b. Wrong ELF architecture (x86_64 instead of AArch64)
            bad_elf_hap = clone_hap_with(
                lambda e: e.__setitem__('libs/arm64-v8a/libopenless_harmony_host.so', make_elf(62)),
                'bad-elf',
            )
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(bad_elf_hap), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'EM_AARCH64', 'x86_64 ELF rejected')

            # 7c. Missing Rime file declared in manifest.json
            bad_rime_hap = clone_hap_with(
                lambda e: e.pop('resources/rawfile/rime/pinyin_simp.schema.yaml'),
                'bad-rime',
            )
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(bad_rime_hap), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'pinyin_simp.schema.yaml', 'missing Rime asset rejected')

            # 7d. Release HAP (app.debug=false) with leaked probe rejected even WITHOUT --forbid-probes flag
            leaked_probe_hap = clone_hap_with(
                lambda e: e.__setitem__(
                    'resources/rawfile/web/index.html',
                    e['resources/rawfile/web/index.html'].replace(
                        b'</body>', b'<script>console.info("[OpenLess System Probe]");</script></body>'
                    ),
                ),
                'leaked-probe-release',
            )
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(leaked_probe_hap), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'forbidden startup probe', 'release HAP with leaked probe rejected automatically')

            # 7e. .app with duplicate stale HAP entries
            dup_app = tmp / 'dup.app'
            with zipfile.ZipFile(dup_app, 'w') as zf:
                zf.writestr('pack.info', json.dumps({'summary': {'app': {'bundleName': 'openless.hm.com', 'version': {'name': ver_name, 'code': int(ver_code)}}}}))
                zf.write(unsigned_hap, 'entry-default-unsigned.hap')
                zf.write(unsigned_hap, 'stale-old.hap')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(dup_app), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'exactly 1 .hap entry', 'duplicate HAP inside .app rejected')

            # 7f. .app with pack.info version mismatch vs inner HAP
            mismatch_app = tmp / 'mismatch.app'
            with zipfile.ZipFile(mismatch_app, 'w') as zf:
                zf.writestr('pack.info', json.dumps({'summary': {'app': {'bundleName': 'openless.hm.com', 'version': {'name': '9.9.9', 'code': int(ver_code)}}}}))
                zf.write(unsigned_hap, 'entry-default-unsigned.hap')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(mismatch_app), str(fx.toolchain), '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'does not match inner HAP', 'pack.info version mismatch rejected')

            # 7g. Packaged index.html still containing type="module" rejected
            mod_html_hap = clone_hap_with(
                lambda e: e.__setitem__(
                    'resources/rawfile/web/index.html',
                    e['resources/rawfile/web/index.html'].replace(
                        b'<script defer src="./assets/index-abc12345.js">',
                        b'<script type="module" src="./assets/index-abc12345.js">',
                    ),
                ),
                'unadapted-module-script',
            )
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(mod_html_hap), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'type="module"', 'unadapted type="module" script rejected')

            # 7h. .app carrying a debug HAP (app.debug=true) rejected even without --channel
            debug_hap_src = debug_dir / 'OpenLess_harmony_arm64.hap'
            debug_in_app = tmp / 'debug-inner.app'
            with zipfile.ZipFile(debug_in_app, 'w') as zf:
                zf.writestr('pack.info', json.dumps({'summary': {'app': {'bundleName': 'openless.hm.com', 'version': {'name': ver_name, 'code': int(ver_code)}}}}))
                zf.write(debug_hap_src, 'entry-default-unsigned.hap')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(debug_in_app), str(fx.toolchain), ver_name, ver_code, '--allow-unsigned'],
                env=fx.base_env(),
            )
            assert_fails(res, 'must not carry a debug HAP', 'debug inner HAP inside .app rejected')

            # 7i. .app signed with a debug profile rejected even without --channel
            debug_signed_app = tmp / 'debug-signed.app'
            unsigned_rel_app = tmp / 'unsigned-rel.app'
            with zipfile.ZipFile(unsigned_rel_app, 'w') as zf:
                zf.writestr('pack.info', json.dumps({'summary': {'app': {'bundleName': 'openless.hm.com', 'version': {'name': ver_name, 'code': int(ver_code)}}}}))
                zf.write(unsigned_hap, 'entry-default-unsigned.hap')
            res = run_cmd(
                [
                    'python3', str(SCRIPTS_DIR / 'sign-harmony-hap.py'),
                    str(fx.toolchain), str(fx.signing_debug),
                    '--prefix', 'debug',
                    '--in-file', str(unsigned_rel_app),
                    '--out-file', str(debug_signed_app),
                ],
                env=fx.base_env(),
            )
            assert_ok(res, 'mock sign .app with debug profile for negative verify test')
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'verify-harmony-hap.sh'), str(debug_signed_app), str(fx.toolchain), ver_name, ver_code],
                env=fx.base_env(),
            )
            assert_fails(res, 'expected "release"', 'debug-signed .app rejected by verify-harmony-hap.sh')

            # 8. Signing profile channel enforcement
            print('8. Testing check-harmony-signing.sh channel/profile enforcement...')
            bad_test_sign = tmp / 'bad-test-signing'
            make_signing_material(bad_test_sign, 'test', profile_type='debug')
            res = run_cmd(['bash', str(SCRIPTS_DIR / 'check-harmony-signing.sh'), str(bad_test_sign), 'test'], env=fx.base_env())
            assert_fails(res, 'requires a "release" distribution profile', 'debug profile rejected for test channel')

            bad_debug_sign = tmp / 'bad-debug-signing'
            make_signing_material(bad_debug_sign, 'debug', profile_type='release')
            res = run_cmd(['bash', str(SCRIPTS_DIR / 'check-harmony-signing.sh'), str(bad_debug_sign), 'debug'], env=fx.base_env())
            assert_fails(res, 'requires a "debug" profile', 'release profile rejected for debug channel')

            bad_bundle_sign = tmp / 'bad-bundle-signing'
            make_signing_material(bad_bundle_sign, 'release', bundle='com.wrong.app')
            res = run_cmd(['bash', str(SCRIPTS_DIR / 'check-harmony-signing.sh'), str(bad_bundle_sign), 'release'], env=fx.base_env())
            assert_fails(res, 'com.wrong.app', 'wrong bundleName in profile rejected')

            no_udid_sign = tmp / 'no-udid-signing'
            make_signing_material(no_udid_sign, 'debug', device_ids=())
            res = run_cmd(['bash', str(SCRIPTS_DIR / 'check-harmony-signing.sh'), str(no_udid_sign), 'debug'], env=fx.base_env())
            assert_fails(res, 'lists no device UDID', 'debug profile without UDID rejected')

            expired_sign = tmp / 'expired-signing'
            make_signing_material(expired_sign, 'release', expired=True)
            res = run_cmd(['bash', str(SCRIPTS_DIR / 'check-harmony-signing.sh'), str(expired_sign), 'release'], env=fx.base_env())
            assert_fails(res, 'outside its window', 'expired profile rejected')

            # 9. Failures preserve pre-existing deliverables & reject dangerous output paths
            print('9. Testing failure preservation of existing deliverables & output path boundaries...')
            keep_note = rel_old / 'user-release-notes.txt'
            keep_note.write_text('do not delete\n', encoding='utf-8')
            pre_hashes = {
                name: sha256_file(rel_old / name)
                for name in (
                    'OpenLess_harmony_arm64.hap',
                    'OpenLess_harmony_arm64-signed.hap',
                    'OpenLess_harmony_arm64-signed.app',
                    'SHA256SUMS',
                    'user-release-notes.txt',
                )
            }

            failure_scenarios = [
                ('hvigor-fail', {'FAKE_HVIGOR_FAIL': '1'}, 'simulated hvigor build failure'),
                ('bad-version-verify-fail', {'FAKE_HVIGOR_BAD_VERSION': '1'}, 'expected'),
                ('sign-fail', {'FAKE_JAVA_FAIL_SIGN': '1'}, 'simulated sign-app failure'),
                ('verify-sig-fail', {'FAKE_JAVA_FAIL_VERIFY': '1'}, 'signature verification failed'),
            ]
            for label, overrides, expected in failure_scenarios:
                env = fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'release',
                    'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_release),
                    **overrides,
                })
                res = run_cmd(['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')], env=env)
                assert_fails(res, expected, f'failure scenario {label}')
                for name, expected_hash in pre_hashes.items():
                    assert sha256_file(rel_old / name) == expected_hash, f'{label} altered pre-existing {name}'
                assert not list(rel_old.glob('.openless-deliver-*')), f'{label} left temp delivery files'
                assert sentinel.read_text(encoding='utf-8') == 'must survive all builds\n'

            # Dangerous output root checks
            file_as_out = tmp / 'not-a-dir'
            file_as_out.write_text('keep me\n', encoding='utf-8')
            for bad_out, expected in (
                ('/', 'must not be filesystem root'),
                (str(HARMONY_ROOT / 'bad-out'), 'HarmonyOS source tree'),
                (str(fx.web_dist / 'bad-out'), 'OPENLESS_HARMONY_WEB_DIST'),
                (str(file_as_out), 'is not a directory'),
            ):
                res = run_cmd(
                    ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                    env=fx.base_env({'OPENLESS_HARMONY_CHANNEL': 'none', 'OPENLESS_HARMONY_OUTPUT': bad_out}),
                )
                assert_fails(res, expected, f'dangerous output root {bad_out}')
            assert file_as_out.read_text(encoding='utf-8') == 'keep me\n'

            # 10. Standalone build-harmony-frontend.sh never signs and isolates under unsigned/<mode>/<ver>-<code>
            print('10. Testing standalone build-harmony-frontend.sh...')
            fx.clear_events()
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'build-harmony-frontend.sh')],
                env=fx.base_env({'OPENLESS_HARMONY_SIGNING_DIR': str(fx.signing_debug)}),
            )
            assert_ok(res, 'standalone build-harmony-frontend.sh')
            standalone_dir = fx.output / 'unsigned' / 'debug' / ver_slug
            assert (standalone_dir / 'OpenLess_harmony_arm64.hap').is_file()
            assert not (standalone_dir / 'OpenLess_harmony_arm64-signed.hap').exists()
            verify_sha256sums_file(standalone_dir, {'OpenLess_harmony_arm64.hap'})
            sign_events = [e for e in fx.read_events() if e['tool'] == 'java-hap-sign-tool' and e['subcmd'] == 'sign-app']
            assert len(sign_events) == 0, f'standalone build-harmony-frontend.sh must never sign: {sign_events}'

            # 11. sign-harmony-hap.py refuses stale duplicate outputs and unknown flags
            print('11. Testing sign-harmony-hap.py boundary checks...')
            stale_dir = tmp / 'stale-outputs'
            stale_dir.mkdir()
            shutil.copyfile(unsigned_hap, stale_dir / 'a-unsigned.hap')
            shutil.copyfile(unsigned_hap, stale_dir / 'b-unsigned.hap')
            res = run_cmd(
                ['python3', str(SCRIPTS_DIR / 'sign-harmony-hap.py'), str(fx.toolchain), str(fx.signing_debug), str(stale_dir), '--prefix', 'debug'],
                env=fx.base_env(),
            )
            assert_fails(res, 'expected exactly 1 unsigned HAP', 'stale duplicate HAPs rejected')

            res = run_cmd(
                ['python3', str(SCRIPTS_DIR / 'sign-harmony-hap.py'), str(fx.toolchain), str(fx.signing_debug), str(stale_dir), '--bogus-flag'],
                env=fx.base_env(),
            )
            assert_fails(res, 'unknown option', 'unknown flag rejected')

            # 12. Clipboard opt-in modifies only staging (never tracked module.json5 or boolean.json)
            print('12. Testing OPENLESS_HARMONY_CLIPBOARD_ACCESS=1 staging-only mutation...')
            module_json5 = HARMONY_ROOT / 'entry/src/main/module.json5'
            bool_json = HARMONY_ROOT / 'entry/src/main/resources/base/element/boolean.json'
            mod_before = sha256_file(module_json5)
            bool_before = sha256_file(bool_json)
            res = run_cmd(
                ['bash', str(SCRIPTS_DIR / 'package-harmony-hap.sh')],
                env=fx.base_env({
                    'OPENLESS_HARMONY_CHANNEL': 'none',
                    'OPENLESS_HARMONY_CLIPBOARD_ACCESS': '1',
                    'OPENLESS_HARMONY_VERSION': '2.0.6',
                    'OPENLESS_HARMONY_VERSION_CODE': '245',
                }),
            )
            assert_ok(res, 'package with OPENLESS_HARMONY_CLIPBOARD_ACCESS=1')
            assert sha256_file(module_json5) == mod_before, 'module.json5 must never be modified!'
            assert sha256_file(bool_json) == bool_before, 'boolean.json must never be modified!'
            clip_hap = fx.output / 'none' / '2.0.6-245' / 'OpenLess_harmony_arm64.hap'
            with zipfile.ZipFile(clip_hap, 'r') as zf:
                mod_in_hap = json.loads(zf.read('module.json').decode('utf-8'))
                perms = [p.get('name') for p in mod_in_hap['module']['requestPermissions']]
                assert 'ohos.permission.READ_PASTEBOARD' in perms, perms

            # Final invariant: AppScope/app.json5 completely untouched
            assert sha256_file(APP_JSON5) == app_json5_before, 'AppScope/app.json5 changed during tests!'
            print('ALL HARMONY PACKAGING REGRESSION TESTS PASSED (12 groups)')
        finally:
            chmod_writable_tree(tmp)


if __name__ == '__main__':
    run_all_tests()
