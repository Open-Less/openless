#!/usr/bin/env bash
# Fault-injection only, not an ArkTS SDK build or actual editor/phone acceptance test.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=$(mktemp -d /tmp/ime-speech-preedit.XXXXXX)
trap 'rm -rf "$OUT"' EXIT
cp "$ROOT/openless-all/harmony/entry/src/main/ets/imeactor/HarmonySpeechPreedit.ets" "$OUT/HarmonySpeechPreedit.ts"
printf '%s\n' "declare module '@kit.IMEKit' { export namespace inputMethodEngine { interface InputClient { getEditorAttributeSync(): {isTextPreviewSupported:boolean}; setPreviewTextSync(text:string,range:{start:number;end:number}):void; finishTextPreviewSync():void; } } }" > "$OUT/kit.d.ts"
"${TSC:-tsc}" --strict --target ES2020 --module commonjs --outDir "$OUT/js" "$OUT/HarmonySpeechPreedit.ts" "$OUT/kit.d.ts"
node "$ROOT/openless-all/harmony/scripts/test-ime-speech-preedit.cjs" "$OUT/js/HarmonySpeechPreedit.js"
