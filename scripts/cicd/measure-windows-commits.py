"""Source-edit benchmark on a persistent hosted worker with a disposable signing key."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

temp = Path(os.environ['RUNNER_TEMP'])
output = temp / 'measurements'
output.mkdir(exist_ok=True)
env = os.environ.copy()
env.update(TAURI_SIGNING_PRIVATE_KEY=(temp / 'updater').read_text().strip(),
           TAURI_SIGNING_PRIVATE_KEY_PASSWORD='rehearsal')
incremental = env['TRIAL_PROFILE'] == 'rustc-incremental'
env.update(CARGO_PROFILE_RELEASE_LTO='off', CARGO_PROFILE_RELEASE_CODEGEN_UNITS='16',
           CARGO_INCREMENTAL='1' if incremental else '0')
print('Effective CARGO_INCREMENTAL', env['CARGO_INCREMENTAL'], flush=True)
tip = '9bc6964c'
commits = subprocess.check_output(['git', 'rev-list', '--first-parent', '-4', tip], text=True).splitlines()[::-1]
assert len(commits) == 4
target = Path('openless-all/windows/src-tauri/target')
exe = target / 'release/openless.exe'
verifier = temp / 'verify-benchmark-signature.mjs'
shutil.copy('scripts/cicd/verify-benchmark-signature.mjs', verifier)
rows = []
for commit, case in zip(commits, ['parent', 'windows', 'core', 'dependency'], strict=True):
    start = time.monotonic()
    subprocess.run(['git', 'switch', '--detach', commit], check=True)
    env['OPENLESS_BUILD_ID'] = commit
    for old in (target / 'release/bundle/nsis').glob('*.exe*'):
        old.unlink()
    subprocess.run(['node', 'scripts/cicd/cli.mjs', 'windows', '--mode', 'release', '--smoke',
                    '--prebuilt-dist', 'openless-all/app/dist'], env=env, check=True)
    package, = (target / 'release/bundle/nsis').glob('*.exe')
    subprocess.run(['node', str(verifier), str(package), str(temp / 'updater.pub')], check=True)
    blob = exe.read_bytes()
    if case != 'parent':
        # The optimizer may inline the comparison in machine instructions.
        # Exercise the new early exit directly, before GUI initialization.
        subprocess.run([exe.resolve(), '--platform-change-e2e'], check=True, timeout=10)
    if case in ('core', 'dependency'):
        assert b'core-change-e2e' in blob
    report = target / 'cargo-timings/cargo-timing.html'
    shutil.copy(report, output / f'{case}.html')
    units = json.JSONDecoder().raw_decode(report.read_text(encoding='utf-8').split('const UNIT_DATA = ', 1)[1])[0]
    query_caches = list((target / 'release/incremental').glob('openless_windows_lib-*/s-*/query-cache.bin'))
    assert bool(query_caches) == incremental, query_caches
    if case == 'dependency':
        assert any(x['name'] == 'serde_json' and 'arbitrary_precision' in x['features'] for x in units)
    row = dict(case=case, sha=commit, seconds=round(time.monotonic()-start, 3), units=len(units),
               cargo_incremental=env['CARGO_INCREMENTAL'], host_query_caches=len(query_caches),
               exe_sha256=hashlib.sha256(blob).hexdigest(), exe_bytes=len(blob), installer_bytes=package.stat().st_size)
    assert all(r['exe_sha256'] != row['exe_sha256'] for r in rows)
    print('MEASUREMENT', json.dumps(row), flush=True)
    rows.append(row)
    (output / 'measurements.json').write_text(json.dumps(rows, indent=2))
