"""Regenerate desktop ASR declarations from the official v1.13.8 sherpa-onnx/c-api/c-api.h.

Usage: python3 scripts/generate-sherpa-bindings.py /path/to/c-api.h [--check]
This is a maintainer operation. Building OpenLess never downloads a header or requires clang.
"""
import hashlib
import re
import sys
from pathlib import Path

header = Path(sys.argv[1]).read_bytes()
if hashlib.sha256(header).hexdigest() != '2a1b95084be8fd1deb3228fcad2fd3f7f0258b64582f7402281ec174c7b7f4ce':
    sys.exit('Expected the official v1.13.8 c-api.h')
source = re.sub(r'/\*.*?\*/|//[^\n]*', '', header.decode(), flags=re.S)
structs = dict(re.findall(r'typedef struct SherpaOnnx(\w+)\s*\{([^}]+)\}', source))
types = {'int32_t': 'i32', 'float': 'f32', 'char': 'c_char', 'void': '()'}
declarations = {}


def rust_type(c_type):
    c_type = ' '.join(c_type.split())
    if c_type.startswith('const ') and c_type.endswith('*'):
        return '*const ' + rust_type(c_type[6:-1])
    if c_type in types:
        return types[c_type]
    name = re.fullmatch(r'SherpaOnnx(\w+)', c_type)[1]
    if name not in declarations:
        if name in structs:
            fields = []
            for field in structs[name].strip().rstrip(';').split(';'):
                ty, key = split_name(field)
                fields.append(f'    pub(super) {key}: {rust_type(ty)},')
            declarations[name] = '#[repr(C)]\n#[derive(Default)]\npub(super) struct ' + name + ' {\n' + '\n'.join(fields) + '\n}'
        else:
            assert re.search(r'typedef struct SherpaOnnx' + name + r'\s+SherpaOnnx' + name + ';', source)
            declarations[name] = '#[repr(C)]\npub(super) struct ' + name + ' {\n    _opaque: [u8; 0],\n}'
    return name


def split_name(decl):
    match = re.fullmatch(r'(.+?[\s*])(\w+)', ' '.join(decl.split()))
    return match[1].strip(), match[2]


symbols = '''GetVersionStr CreateOfflineRecognizer DestroyOfflineRecognizer CreateOfflineStream
DestroyOfflineStream AcceptWaveformOffline OfflineStreamSetOption OfflineStreamHasOption
DecodeOfflineStream GetOfflineStreamResultAsJson DestroyOfflineStreamResultJson
CreateOnlineRecognizer DestroyOnlineRecognizer CreateOnlineStream DestroyOnlineStream
OnlineStreamAcceptWaveform IsOnlineStreamReady DecodeOnlineStream GetOnlineStreamResultAsJson
DestroyOnlineStreamResultJson OnlineStreamReset OnlineStreamInputFinished OnlineStreamIsEndpoint
OnlineStreamSetOption OnlineStreamHasOption'''.split()
functions = []
for symbol in symbols:
    ret, args = re.search(r'SHERPA_ONNX_API\s+([\w\s*]+?)SherpaOnnx' + symbol + r'\(\s*([^()]*)\);', source).groups()
    arguments = ', '.join(rust_type(split_name(arg)[0]) for arg in args.split(',') if arg.strip())
    result = rust_type(ret)
    functions.append(f'    SherpaOnnx{symbol}({arguments}) -> {result},')

output = '// Generated from k2-fsa/sherpa-onnx v1.13.8 by scripts/generate-sherpa-bindings.py.\nuse std::ffi::c_char;\n\n'
output += '\n\n'.join(declarations.values()) + '\n\nsymbols! {\n' + '\n'.join(functions) + '\n}\n'
path = Path(__file__).resolve().parents[1] / 'src-tauri/src/asr/local/sherpa_engine/ffi.rs'
if '--check' in sys.argv:
    if path.read_text() != output:
        sys.exit('Desktop Sherpa ABI differs from the pinned header')
else:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(output)
