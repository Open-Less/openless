#!/usr/bin/env python3
"""Verify fresh Rust/N-API provenance without confusing stripping with stale code.
Usage: verify-harmony-native-artifacts.py HAP BUILD_PROJECT [CARGO_TARGET_DIR]
The build script honors CARGO_TARGET_DIR; this verifier must honor the same path.
"""
import hashlib
import json
import os
from pathlib import Path
import struct
import sys
import zipfile


def allocated_sections(blob):
    if blob[:6] != b'\x7fELF\x02\x01':
        raise ValueError('expected little-endian ELF64')
    offset = struct.unpack_from('<Q', blob, 40)[0]
    size, count, strings = struct.unpack_from('<HHH', blob, 58)
    sections = [struct.unpack_from('<IIQQQQIIQQ', blob, offset + i * size) for i in range(count)]
    names = blob[sections[strings][4]:sections[strings][4] + sections[strings][5]]
    result = {}
    for section in sections:
        if section[2] & 2:  # SHF_ALLOC: code/data loaded by the dynamic loader.
            name = names[section[0]:].split(b'\0', 1)[0].decode()
            content = blob[section[4]:section[4] + section[5]] if section[1] != 8 else b''
            result[name] = (section[3], section[5], hashlib.sha256(content).hexdigest())
    return result


def verify(hap, project, target):
    rust = target / 'aarch64-unknown-linux-ohos/release/libopenless_harmony_host.so'
    staged = project / 'entry/src/main/libs/arm64-v8a/libopenless_harmony_host.so'
    if rust.read_bytes() != staged.read_bytes():
        raise ValueError('staged Rust host differs from the configured cargo output')
    with zipfile.ZipFile(hap) as archive:
        host = archive.read('libs/arm64-v8a/libopenless_harmony_host.so')
        if allocated_sections(host) != allocated_sections(rust.read_bytes()):
            raise ValueError('packaged Rust loaded sections differ from the configured cargo output')
        napi = archive.read('libs/arm64-v8a/libopenless_harmony.so')
        candidates = (project / 'entry/build/default').rglob('libopenless_harmony.so')
        matches = [str(path) for path in candidates if path.read_bytes() == napi]
        if not matches:
            raise ValueError('packaged N-API differs from all native build outputs')
    return {'hap': str(hap), 'hapSha256': hashlib.sha256(hap.read_bytes()).hexdigest(),
            'rustOutput': str(rust), 'rustSha256': hashlib.sha256(rust.read_bytes()).hexdigest(),
            'rustAllocatedSectionsMatch': True,
            'napiSha256': hashlib.sha256(napi).hexdigest(), 'napiMatchingBuildOutputs': matches}


if __name__ == '__main__':
    if not 3 <= len(sys.argv) <= 4:
        sys.exit(__doc__)
    cache = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache'))
    target = Path(sys.argv[3] if len(sys.argv) == 4 else os.environ.get('CARGO_TARGET_DIR', cache / 'harmony/rust-target'))
    print(json.dumps(verify(Path(sys.argv[1]), Path(sys.argv[2]), target), indent=2))
