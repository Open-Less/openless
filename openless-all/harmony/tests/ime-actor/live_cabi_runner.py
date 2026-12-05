#!/usr/bin/env python3
"""Test-only opaque line transport to the REAL Harmony Rust C ABI, not a fake Core."""
import ctypes
import json
import os
import sys

library = ctypes.CDLL(os.environ['IME_HARMONY_LIVE_LIBRARY'])
call = library.openless_ime_actor_live_call
call.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_char_p]
call.restype = ctypes.c_void_p
free = library.openless_free
free.argtypes = [ctypes.c_void_p]
free.restype = None
for line in sys.stdin:
    request = json.loads(line)
    pointer = call(*(str(request.get(k, '')).encode('utf-8') for k in ['operation', 'handle', 'payload']))
    try:
        result = ctypes.string_at(pointer).decode('utf-8')
        print(result, flush=True)
    finally:
        free(pointer)
