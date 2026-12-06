#!/usr/bin/env python3
"""Test-only opaque line transport to the REAL Harmony Rust C ABI, not a fake Core."""
import ctypes
import json
import os
import sys
import tempfile

# Dedicated empty native backend for the real provider-route negative test. No user profile.
profile = tempfile.TemporaryDirectory(prefix='ime15-provider-')

library = ctypes.CDLL(os.environ['IME_HARMONY_LIVE_LIBRARY'])
call = library.openless_ime_actor_live_call
call.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_char_p]
call.restype = ctypes.c_void_p
free = library.openless_free
free.argtypes = [ctypes.c_void_p]
free.restype = None
invoke = library.openless_invoke
invoke.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
invoke.restype = ctypes.c_void_p
speech_initialized = False
for line in sys.stdin:
    request = json.loads(line)
    if request.get('operation') == 'ime_speech_invoke':
        if not speech_initialized:
            init = library.openless_init
            init.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
            init.restype = ctypes.c_void_p
            p = init((profile.name + '/data').encode(), (profile.name + '/cache').encode())
            try:
                if not json.loads(ctypes.string_at(p)).get('ok'):
                    raise RuntimeError('isolated speech backend init failed')
            finally:
                free(p)
            speech_initialized = True
        frame = json.loads(request['payload'])
        pointer = invoke(frame['command'].encode(), json.dumps(frame['args']).encode())
    elif request.get('operation') == 'ime_translate_invoke':
        args = {'handle': request['handle'], 'frame': request['payload'],
                'dataDir': profile.name + '/data', 'cacheDir': profile.name + '/cache'}
        pointer = invoke(b'ime_translate', json.dumps(args).encode('utf-8'))
    else:
        pointer = call(*(str(request.get(k, '')).encode('utf-8') for k in ['operation', 'handle', 'payload']))
    try:
        result = ctypes.string_at(pointer).decode('utf-8')
        if request.get('operation') == 'ime_translate_invoke':
            probe = invoke(b'get_settings', b'{}')
            try:
                initialized = json.loads(ctypes.string_at(probe)).get('ok', False)
            finally:
                free(probe)
            reply = json.loads(result)
            reply['backend_initialized'] = initialized
            result = json.dumps(reply)
        print(result, flush=True)
    finally:
        free(pointer)
