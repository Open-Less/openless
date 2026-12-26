#!/usr/bin/env python3
"""Sign a HarmonyOS HAP or App Pack with external signing material.

Usage:
    # Explicit single-file mode (preferred, prevents signing stale outputs):
    sign-harmony-hap.py TOOLCHAIN SIGNING_DIR --prefix <debug|test|release> \
        --in-file INPUT.{hap|app} --out-file OUTPUT.{hap|app}

    # Legacy directory mode (requires exactly one unsigned target in OUTPUT_DIR):
    sign-harmony-hap.py TOOLCHAIN SIGNING_DIR OUTPUT_DIR [--release] [--prefix NAME] [--skip-hap]

Signing material layout inside SIGNING_DIR:

    debug.cer / debug.p7b / debug.p12 / keystore-password      # local debug builds
    release.cer / release.p7b / release.p12 / keystore-password # AppGallery production
    test.cer / test.p7b / test.p12 / keystore-password          # AppGallery test channel

Passwords may also come from HARMONY_KEYSTORE_PASSWORD and HARMONY_KEY_PASSWORD.
"""
import os
from pathlib import Path
import shutil
import subprocess
import sys

VALID_PREFIXES = frozenset({'debug', 'test', 'release'})


def parse_args(argv):
    release = False
    prefix_override = ''
    skip_hap = False
    in_file = ''
    out_file = ''
    positional = []

    rest = list(argv)
    while rest:
        argument = rest.pop(0)
        if argument == '--release':
            release = True
        elif argument == '--prefix':
            if not rest:
                sys.exit('error: --prefix requires a value')
            prefix_override = rest.pop(0)
        elif argument == '--skip-hap':
            skip_hap = True
        elif argument == '--in-file':
            if not rest:
                sys.exit('error: --in-file requires a path')
            in_file = rest.pop(0)
        elif argument == '--out-file':
            if not rest:
                sys.exit('error: --out-file requires a path')
            out_file = rest.pop(0)
        elif argument.startswith('--'):
            sys.exit(f'error: unknown option {argument!r}')
        else:
            positional.append(argument)

    if bool(in_file) != bool(out_file):
        sys.exit('error: --in-file and --out-file must be passed together')

    if in_file:
        if len(positional) != 2:
            sys.exit(__doc__)
        if skip_hap:
            sys.exit('error: --skip-hap cannot be combined with --in-file/--out-file')
        toolchain, signing = map(Path, positional)
        output_dir = None
    else:
        if len(positional) != 3:
            sys.exit(__doc__)
        toolchain, signing, output_dir = map(Path, positional)

    prefix = prefix_override or ('release' if release else 'debug')
    if prefix not in VALID_PREFIXES:
        sys.exit(f'error: signing prefix must be one of {sorted(VALID_PREFIXES)}, got {prefix!r}')

    return toolchain, signing, output_dir, prefix, skip_hap, in_file, out_file


def redact(text: str, *secrets: str) -> str:
    result = text
    for secret in secrets:
        if secret:
            result = result.replace(secret, '[redacted]')
    return result


def sign_package(jar: Path, signing: Path, prefix: str, key_alias: str,
                 password: str, key_password: str, source: Path, target: Path):
    """`hap-sign-tool sign-app` handles both `.hap` and `.app` archives."""
    if not source.is_file():
        sys.exit(f'error: signing input does not exist: {source}')
    if source.suffix not in ('.hap', '.app'):
        sys.exit(f'error: signing input must be .hap or .app: {source}')
    if target.suffix != source.suffix:
        sys.exit(f'error: signing output suffix {target.suffix!r} does not match input {source.suffix!r}')
    if Path(os.path.realpath(source)) == Path(os.path.realpath(target)):
        sys.exit(f'error: signing output must not overwrite input in place: {source}')

    target.parent.mkdir(parents=True, exist_ok=True)
    temp_target = target.parent / f'.{target.name}.{os.getpid()}.signing.tmp'
    if temp_target.exists():
        temp_target.unlink()

    argv = [
        'java', '-jar', str(jar), 'sign-app', '-mode', 'localSign',
        '-keyAlias', key_alias,
        '-appCertFile', str(signing / f'{prefix}.cer'),
        '-profileFile', str(signing / f'{prefix}.p7b'),
        '-inFile', str(source),
        '-signAlg', 'SHA256withECDSA',
        '-keystoreFile', str(signing / f'{prefix}.p12'),
        '-keystorePwd', password,
        '-keyPwd', key_password,
        '-outFile', str(temp_target),
        '-compatibleVersion', '12',
        '-signCode', '1',
    ]
    try:
        result = subprocess.run(argv, capture_output=True, text=True)
        combined = redact(result.stdout + result.stderr, password, key_password)
        if combined.strip():
            print(combined.rstrip())
        if result.returncode != 0:
            sys.exit(result.returncode)
        if not temp_target.is_file() or temp_target.stat().st_size == 0:
            sys.exit(f'error: hap-sign-tool produced no signed output for {source}')
        os.chmod(temp_target, 0o644)
        os.replace(temp_target, target)
    finally:
        if temp_target.exists():
            temp_target.unlink()

    print('Signed:', target)


def main():
    toolchain, signing, output_dir, prefix, skip_hap, in_file, out_file = parse_args(sys.argv[1:])

    if not shutil.which('java'):
        sys.exit('error: java not found on PATH; cannot run hap-sign-tool.jar')

    key_alias = os.environ.get('HARMONY_KEY_ALIAS') or f'harmony-{prefix}'

    password = os.environ.get('HARMONY_KEYSTORE_PASSWORD', '').strip()
    if not password:
        password_file = signing / 'keystore-password'
        if not password_file.is_file():
            sys.exit(f'error: missing signing password: set HARMONY_KEYSTORE_PASSWORD or {password_file}')
        password = password_file.read_text(encoding='utf-8').strip()
    if not password:
        sys.exit('error: HarmonyOS keystore password is empty')

    key_password = os.environ.get('HARMONY_KEY_PASSWORD', '').strip()
    if not key_password:
        key_password_file = signing / 'key-password'
        if key_password_file.is_file():
            key_password = key_password_file.read_text(encoding='utf-8').strip()
    key_password = key_password or password

    required = [signing / f'{prefix}.cer', signing / f'{prefix}.p7b', signing / f'{prefix}.p12']
    missing = [str(path) for path in required if not path.is_file() or path.stat().st_size == 0]
    if missing:
        sys.exit(f'error: missing or empty HarmonyOS signing material: {", ".join(missing)}')

    jar = toolchain / 'sdk/default/openharmony/toolchains/lib/hap-sign-tool.jar'
    if not jar.is_file():
        sys.exit(f'error: missing hap-sign-tool.jar under {toolchain}')

    if in_file:
        sign_package(jar, signing, prefix, key_alias, password, key_password, Path(in_file), Path(out_file))
        return

    if not output_dir.is_dir():
        sys.exit(f'error: output directory does not exist: {output_dir}')

    hap_candidates = [] if skip_hap else sorted(output_dir.glob('*-unsigned.hap'))
    app_candidates = sorted(output_dir.glob('*-unsigned.app'))

    if not skip_hap and len(hap_candidates) != 1:
        sys.exit(f'error: expected exactly 1 unsigned HAP in {output_dir}, found {len(hap_candidates)}')
    if skip_hap and len(app_candidates) != 1:
        sys.exit(f'error: expected exactly 1 unsigned App Pack in {output_dir}, found {len(app_candidates)}')
    if not skip_hap and len(app_candidates) > 1:
        sys.exit(f'error: refusing to sign multiple unsigned App Packs in {output_dir} ({len(app_candidates)} found)')

    if hap_candidates:
        signed_hap = output_dir / 'entry-default-signed.hap'
        sign_package(jar, signing, prefix, key_alias, password, key_password, hap_candidates[0], signed_hap)

    for candidate in app_candidates:
        app_signed = candidate.with_name(candidate.name.replace('-unsigned', '-signed'))
        sign_package(jar, signing, prefix, key_alias, password, key_password, candidate, app_signed)


if __name__ == '__main__':
    main()
