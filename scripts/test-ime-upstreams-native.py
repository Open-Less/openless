#!/usr/bin/env python3
"""Linux host: production Rime C++/JNI + real Wanxiang + Core C ABI/JNI.
Run build-mobile-rime.py harmony --wanxiang first, build both Rust host cdylibs,
and supply JAVA_HOME, JSON_JAR, IME_LIVE_JNI_LIBRARY, IME_HARMONY_LIVE_LIBRARY.
Never substitutes a fixture for librime or redirects CARGO_TARGET_DIR.
"""
import argparse
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import shutil

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / 'openless-all/app'
CACHE = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache'))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--data', type=Path, default=CACHE / 'mobile-rime/data')
    parser.add_argument('--output', type=Path, default=CACHE / 'agent/scratch/ime-upstreams-native')
    args = parser.parse_args()
    assets = load('assets', APP / 'scripts/ime-assets.py')
    builder = load('builder', APP / 'scripts/build-mobile-rime.py')
    out = assets.external_output(args.output)
    data = assets.external_output(args.data)
    assert (data / 'wanxiang-lts-zh-hans.gram').is_file(), 'Use --wanxiang to verify model AND fallback'
    assert assets.sha256(data / 'wanxiang-lts-zh-hans.gram') == assets.SOURCES['wanxiang-lts-zh-hans.gram'][1]
    out.mkdir(parents=True, exist_ok=True)
    src = {name: builder.CACHE / 'sources' / (name + '-' + ref) for name, (_, ref) in builder.SOURCES.items()}
    # Verify all reused octagram bytes, then patch a build-local copy just like the
    # mobile builder. The shared archive-bound cache must remain immutable.
    repo, ref = builder.SOURCES['octagram']
    verified = builder.fetch('octagram-' + ref, f'https://codeload.github.com/{repo}/tar.gz/{ref}')
    working = out / 'octagram-source'
    if working.exists():
        shutil.rmtree(working)
    shutil.copytree(verified, working)
    src['octagram'] = working
    builder.patch_octagram(working)
    assert builder.source_matches_archive(verified, builder.CACHE / 'downloads' / ('octagram-' + ref + '.tar.gz'))
    assert 'language.empty() || !GetDb(language)' in (src['octagram'] / 'src/octagram.cc').read_text()
    jdk = Path(os.environ['JAVA_HOME'])
    json_jar = os.environ['JSON_JAR']
    for name in ('IME_LIVE_JNI_LIBRARY', 'IME_HARMONY_LIVE_LIBRARY'):
        assert Path(os.environ[name]).is_file(), name
    includes = [src['rime'] / 'src', src['rime'] / 'include', builder.CACHE / 'harmony/build-rime/src',
                builder.CACHE / 'sources/boost-1.85.0', src['opencc'] / 'deps/marisa-0.2.6/include',
                src['octagram'] / 'src', src['predict'] / 'src', jdk / 'include', jdk / 'include/linux']
    library = out / 'rime-engine.so'
    subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++17', '-O2', '-fPIC', '-shared',
                    '-DOPENLESS_OCTAGRAM=1', '-DOPENLESS_PREDICT_DB=1',
                    *('-I' + str(path) for path in includes),
                    str(APP / 'mobile-ime/rime_engine.cpp'), str(APP / 'mobile-ime/android_jni.cpp'),
                    str(ROOT / 'scripts/tests/ime-pro-rime-driver.cpp'),
                    str(ROOT / 'scripts/tests/ime-upstreams-rime-driver.cpp'),
                    *(str(path) for path in sorted((src['octagram'] / 'src').glob('*.cc'))),
                    str(src['predict'] / 'src/predict_db.cc'), '-Wl,-l:librime.so.1', '-Wl,-l:libmarisa.so.1',
                    '-o', str(library)], check=True)
    profiles = Path(tempfile.mkdtemp(prefix='profiles-', dir=out))
    env = {**os.environ, 'IME_PRO_RIME_LIBRARY': str(library), 'IME_TEST_OCTAGRAM': '1'}
    for name, dataset in [('model', data), ('fallback', out / 'data-no-model')]:
        if name == 'fallback':
            dataset.mkdir(exist_ok=True)
            (dataset / 'wanxiang-lts-zh-hans.gram').unlink(missing_ok=True)
            for path in data.iterdir():
                target = dataset / path.name
                if path.is_file() and not path.name.startswith('wanxiang') and not target.exists():
                    os.link(path, target)
        user = profiles / ('user-' + name)
        user.mkdir(exist_ok=True)
        scenario = {**env, 'IME_PRO_RIME_DATA': str(dataset), 'IME_PRO_RIME_USER': str(user)}
        subprocess.run(['python3', str(ROOT / 'scripts/test-ime-pro-real-rime.py')], env=scenario, check=True)
        if name == 'model':
            scenario['IME_PRO_RIME_USER'] = str(profiles / 'user-wubi')
            subprocess.run(['python3', str(ROOT / 'scripts/test-ime-wubi-real-rime.py')], env=scenario, check=True)
        classes = out / 'classes'
        classes.mkdir(exist_ok=True)
        subprocess.run([str(jdk / 'bin/javac'), '-cp', json_jar, '-d', str(classes),
                        str(ROOT / 'scripts/tests/ime-live-jni/ImeUpstreamsJni.java')], check=True)
        subprocess.run([str(jdk / 'bin/java'), '-cp', str(classes) + os.pathsep + json_jar,
                        'com.openless.app.ImeUpstreamsJni', str(profiles / ('jni-user-' + name))],
                       env=scenario, check=True)
    print('PASS: actual model and no-model fallback, Core C ABI, production Rime + Core JNI')
