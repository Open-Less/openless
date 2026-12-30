#!/usr/bin/env python3
"""JSONL transport for the REAL production Rime bridge; no synthetic decoder.
Disposable non-learning sessions only. Caller must supply a locally built library and
approved public resources. This test process owns the engine until exit (lease stub).
"""
import ctypes
import json
import os
import sys
import tempfile
from pathlib import Path


def main():
    library, data = map(Path, sys.argv[1:])
    if not library.is_file() or not data.is_dir():
        raise ValueError('real Rime library and approved data directory required')
    lib = ctypes.CDLL(str(library.resolve()))
    lib.openless_rime_request.argtypes = [ctypes.c_char_p] * 3
    lib.openless_rime_request.restype = ctypes.c_void_p
    lib.openless_rime_free.argtypes = [ctypes.c_void_p]
    acquire_type = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint64, ctypes.c_size_t, ctypes.c_void_p)
    release_type = ctypes.CFUNCTYPE(None, ctypes.c_void_p)
    acquire = acquire_type(lambda *_: 1)
    release = release_type(lambda _: None)
    lib.openless_rime_bind_resources.argtypes = [acquire_type, release_type]
    lib.openless_rime_bind_resources(acquire, release)

    def call(op, session='', arg=''):
        ptr = lib.openless_rime_request(*[s.encode() for s in (op, session, arg)])
        if not ptr:
            raise RuntimeError('null native reply')
        try:
            result = json.loads(ctypes.string_at(ptr))
        finally:
            lib.openless_rime_free(ptr)
        if not result.get('ok'):
            raise RuntimeError(result.get('error', 'native engine error'))
        return result

    # Full public dictionaries can compile to hundreds of MB: keep disposable deployment
    # output on the external scratch disk, not /tmp's memory-backed filesystem.
    scratch = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache')) / 'agent/scratch'
    scratch.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ime-real-replay-', dir=scratch) as user:
        call('initialize', str(data.resolve()), user)
        sessions = {mode: call('create_exact')['session'] for mode in ('baseline', 'treatment')}
        print(json.dumps(call('identity')), flush=True)
        try:
            for line in sys.stdin:
                req = json.loads(line)
                result = call('decode_batch', sessions[req['mode']], req['input'])
                print(json.dumps(result, ensure_ascii=False), flush=True)
        finally:
            for session in sessions.values():
                call('destroy', session)
            # Standalone test process: retire all Rime workers before unloading.
            if hasattr(lib, 'openless_rime_test_shutdown'):
                lib.openless_rime_test_shutdown()


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        print(f'real Rime replay failed: {error}', file=sys.stderr)
        sys.exit(1)
