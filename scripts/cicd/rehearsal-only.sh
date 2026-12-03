#!/usr/bin/env bash
set -euo pipefail
mkdir -p "$RUNNER_TEMP/shim" "$RUNNER_TEMP/draft"
cat > "$RUNNER_TEMP/shim/gh" <<'GH_SHIM'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'release view') echo '{"isDraft":true,"assets":[]}' ;;
  'release upload') shift 6; cp -- "$@" "$RUNNER_TEMP/draft/" ;;
  *) echo 'Unexpected external release operation' >&2; exit 1 ;;
esac
GH_SHIM
chmod +x "$RUNNER_TEMP/shim/gh"
export PATH="$RUNNER_TEMP/shim:$PATH"
export RELEASE_TAG="v$(cut -d+ -f1 VERSION)-tauri" LINUX_ACCEPTED_RELEASE_TAG="v$(cut -d+ -f1 VERSION)-tauri"
export TAURI_SIGNING_PRIVATE_KEY="$(cat .rehearsal-keys/updater)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=rehearsal
node scripts/cicd/cli.mjs release publish "$RELEASE_TAG" --platforms all --artifacts-dir "$RUNNER_TEMP/raw" --stage-dir "$RUNNER_TEMP/stage" --updater-dir "$RUNNER_TEMP/updater" --aliases-dir "$RUNNER_TEMP/aliases"
base64 -d .rehearsal-keys/updater.pub > "$RUNNER_TEMP/pubkey"
python3 - <<'PY'
import base64, importlib.util, json, os, subprocess
from pathlib import Path
r=Path(os.environ['RUNNER_TEMP']); d=r/'draft'; tag=os.environ['RELEASE_TAG']
spec=importlib.util.spec_from_file_location('mirror','scripts/cicd/lib/release/mirror-oss.py'); m=importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
def verify(path,sig):
    signature=r/'verify.minisig'; signature.write_bytes(base64.b64decode(sig,validate=True))
    subprocess.run(['minisign','-Vm',str(path),'-p',str(r/'pubkey'),'-x',str(signature),'-q'], check=True)
subprocess.run(['sha256sum','--strict','--check','SHA256SUMS'],cwd=d,check=True)
m.generate_manifests(d,tag,'beta','2026-12-03T00:00:00Z',r/'verified-updates',verify)
for source,target,ttl in [(d,'releases/'+tag,31536000),(r/'aliases','aliases',300),(r/'verified-updates','updates/beta',60)]:
    m.rclone_copy_dir(source,str(r/'isolated-store'/target),f'public, max-age={ttl}',600)
received=r/'isolated-store'/'releases'/tag
subprocess.run(['sha256sum','--strict','--check','SHA256SUMS'],cwd=received,check=True)
assert sorted(p.name for p in d.iterdir())==sorted(p.name for p in received.iterdir())
assert len(list(received.glob('OpenLess_*_ios_arm64-*-unsigned.ipa')))==1
assert any(received.glob('OpenLess-Linux-*.deb')) and any(received.glob('OpenLess-Linux-*.rpm'))
assert (received/'OpenLess_harmony_arm64.hap').is_file()
assert len(list((r/'isolated-store/updates/beta').glob('*.json')))==14
print('Verified updater targets:',len(m.UPDATER_TARGETS),'release files:',len(list(received.iterdir())),'bytes:',sum(p.stat().st_size for p in received.iterdir()))
PY
