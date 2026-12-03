"""Check that Gradle packaged this build's exact native code and signed the APK."""
import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import zipfile


apk, abi, staged, expected, keystore = sys.argv[1:]
source = Path(staged).resolve(strict=True)
if not source.samefile(expected):
    raise ValueError('Staged JNI library is from a different Cargo target')
ndk = Path(os.environ['ANDROID_NDK_HOME']) / 'toolchains/llvm/prebuilt/linux-x86_64/bin'
with tempfile.TemporaryDirectory() as temp:
    packaged = Path(temp) / 'libopenless_lib.so'
    with zipfile.ZipFile(apk) as archive:
        entry = f'lib/{abi}/libopenless_lib.so'
        if archive.namelist().count(entry) != 1:
            raise ValueError(f'Expected exactly one {entry}')
        data = archive.read(entry)
        packaged.write_bytes(data)
    machine = {'arm64-v8a': 183, 'armeabi-v7a': 40, 'x86': 3, 'x86_64': 62}[abi]
    if data[:4] != b'\x7fELF' or struct.unpack_from('<H', data, 18)[0] != machine:
        raise ValueError(f'Packaged ELF is not for {abi}')
    symbols = subprocess.check_output([ndk / 'llvm-nm', '--dynamic', '--defined-only', packaged], text=True)
    if not re.search(r'\bJava_app_tauri_plugin_PluginManager_handlePluginResponse$', symbols, re.M):
        raise ValueError('Missing Tauri mobile entry point in the delivered JNI library')
    if data != source.read_bytes():
        stripped = Path(temp) / 'stripped.so'
        subprocess.run([ndk / 'llvm-strip', '--strip-unneeded', '-o', stripped, source], check=True)
        if data != stripped.read_bytes():
            raise ValueError('APK does not contain the verified Cargo library after stripping')
build_tools = Path(os.environ['ANDROID_HOME']) / 'build-tools'
tools = max((p for p in build_tools.iterdir() if re.fullmatch(r'\d+\.\d+\.\d+', p.name)),
            key=lambda p: tuple(map(int, p.name.split('.'))))
cert = subprocess.check_output(['keytool', '-exportcert', '-keystore', keystore, '-storepass:env',
                                'ANDROID_KEYSTORE_PASSWORD', '-alias', os.environ['ANDROID_KEY_ALIAS']])
result = subprocess.check_output([tools / 'apksigner', 'verify', '--print-certs', apk], text=True)
signers = re.findall(r'^Signer (?:#\d+|\(minSdkVersion=\d+, maxSdkVersion=\d+\)) certificate SHA-256 digest: ([a-fA-F0-9]{64})$', result, re.M)
if {digest.lower() for digest in signers} != {hashlib.sha256(cert).hexdigest()}:
    raise ValueError(f'APK signer differs from the configured release certificate ({len(signers)} signer records)')
print(f'Verified {abi} JNI bytes, ELF architecture, Tauri entry point and Android release certificate')
