#!/usr/bin/env python3
"""Regenerate the Android-only offline license catalog from resolved runtime graphs.

Run :app:exportRuntimeDependencies first, then supply its TSV and the Rime data
prepared by build-mobile-rime.py. Never changes CARGO_TARGET_DIR. Cargo's normal
Android edges exclude test-only dependencies and unrelated desktop targets.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]


def command(*args):
    return subprocess.check_output(args, text=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--gradle-report', type=Path, required=True)
    parser.add_argument('--rime-data', type=Path, required=True)
    parser.add_argument('--cache', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=ROOT / 'assets/android-licenses.json')
    parser.add_argument('--check', action='store_true', help='Fail if the checked-in catalog differs')
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    entries, notices = [], {}

    def add(section, name, version, license, source, texts=()):
        ids = []
        for text in texts:
            if not text.strip():
                continue
            digest = hashlib.sha256(text.encode()).hexdigest()
            notices[digest] = text
            ids.append(digest)
        entries.append(dict(section=section, name=name, version=version,
                            license=license, source=source, notices=ids))

    def fetch(url):
        file = args.cache / hashlib.sha256(url.encode()).hexdigest()
        if not file.exists():
            with urllib.request.urlopen(url, timeout=60) as response:
                file.write_bytes(response.read())
        return file.read_text()

    apache = (args.rime_data / 'pinyin-LICENSE').read_text()
    # Reviewed license families of the actual resolved Android runtime artifacts.
    # Google SDK/ML Kit binaries are NOT open source; keep their terms separate.
    for line in args.gradle_report.read_text().splitlines():
        group, name, version = line.split('\t')
        if group.startswith('com.google.mlkit') or name == 'play-services-code-scanner':
            license, source = 'ML Kit Terms of Service (proprietary)', 'https://developers.google.com/ml-kit/terms'
        elif group in ('com.google.android.gms', 'com.google.android.odml'):
            license, source = 'Android SDK License (proprietary)', 'https://developer.android.com/studio/terms.html'
        elif group == 'dev.rikka.shizuku':
            license, source = 'MIT', 'https://github.com/RikkaApps/Shizuku-API'
        elif group.startswith(('androidx.', 'org.jetbrains',
                               'com.google.firebase', 'com.google.android.datatransport')) or group in ('javax.inject', 'com.google.guava'):
            license, source = 'Apache-2.0', 'https://www.apache.org/licenses/LICENSE-2.0'
        else:
            raise ValueError('Review new Android runtime license: ' + line)
        add('sdk' if 'proprietary' in license else 'android', group + ':' + name,
            version, license, source, [apache] if license == 'Apache-2.0' else
            [fetch('https://raw.githubusercontent.com/RikkaApps/Shizuku-API/ffb074f10cf615ca96f2153b1aee604a50503be0/LICENSE')]
            if group == 'dev.rikka.shizuku' else [])

    cargo = ['cargo', '--offline']
    manifest = str(ROOT / 'rust/Cargo.toml')
    metadata = json.loads(command(*cargo, 'metadata', '--manifest-path', manifest, '--locked',
                                  '--filter-platform', 'aarch64-linux-android', '--format-version', '1'))
    tree = command(*cargo, 'tree', '--manifest-path', manifest, '--locked', '--target',
                   'aarch64-linux-android', '--edges', 'normal', '--prefix', 'none', '--format', '{p}')
    runtime = {tuple(line.split()[:2]) for line in tree.splitlines()}
    for package in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
        if (package['name'], 'v' + package['version']) not in runtime:
            continue
        if package['name'] == 'openless-android-host':
            continue  # Application, not a third-party crate; OpenLess is listed below.
        directory = Path(package['manifest_path']).parent
        files = sorted({p for pattern in ('LICENSE*', 'LICENCE*', 'COPYING*', 'NOTICE*', 'UNLICENSE*')
                        for p in directory.glob(pattern) if p.is_file()})
        if package['license_file']:
            files = sorted(set(files) | {directory / package['license_file']})
        license = package['license']
        if not license and package['name'] in ('micyou-dsp', 'micyou-infer'):
            license = 'GPL-3.0 with MicYou Plugin Exception 1.0'
        if not license:
            raise ValueError('Missing crate license: ' + package['name'])
        texts = [f.name + '\n\n' + f.read_text(errors='replace') for f in files]
        # Some published crates omit license files. Keep their declaration explicit,
        # not a fabricated upstream copyright notice. Use root project licenses for
        # workspace code and the pinned upstream texts for JNI/Rhai code generators.
        if not texts:
            if package['name'] == 'openless-core':
                texts = [(REPO / 'LICENSE').read_text()]
            elif package['name'] == 'jni-sys-macros':
                texts = [fetch('https://raw.githubusercontent.com/jni-rs/jni-sys/64d77b7a5f119d7b55b4e2c169a4668067ff59e6/' + f) for f in ('LICENSE-APACHE', 'LICENSE-MIT')]
            elif package['name'] == 'rhai_codegen':
                texts = [fetch('https://raw.githubusercontent.com/rhaiscript/rhai/b247dd730de3f2c97fa1e46f138a17f9d844de67/' + f) for f in ('LICENSE-APACHE.txt', 'LICENSE-MIT.txt')]
            else:
                texts = [f"Declared in the published Cargo.toml: {license}. The published crate does not include a separate license text."]
                if license == 'Apache-2.0':
                    texts.append(apache)
        add('rust', package['name'], package['version'], license,
            package['repository'] or 'https://crates.io/crates/' + package['name'], texts)

    data = args.rime_data
    native = [
        ('librime', '1.17.0', 'BSD-3-Clause', 'librime-LICENSE'),
        ('librime-octagram', '57d18b9f', 'BSD-3-Clause', 'librime-octagram-LICENSE'),
        ('librime-predict', '920bd41e', 'BSD-3-Clause', 'librime-predict-LICENSE'),
        ('Boost', '1.85.0', 'BSL-1.0', 'boost-LICENSE'),
        ('yaml-cpp', '0.8.0', 'MIT', 'yaml-cpp-LICENSE'),
        ('LevelDB', '1.23', 'BSD-3-Clause', 'leveldb-LICENSE'),
        ('OpenCC', '1.1.9', 'Apache-2.0', 'opencc-LICENSE'),
        ('marisa-trie', '0.2.6', 'BSD-2-Clause OR LGPL-2.1-or-later', 'marisa-LICENSE'),
        ('rime-pinyin-simp', '0c6861ef', 'Apache-2.0', 'pinyin-LICENSE'),
        ('rime-prelude', '082425ea', 'LGPL-3.0', 'prelude-LICENSE'),
        ('rime-ice (including melt_eng)', 'da1fbe60', 'GPL-3.0', 'rime-ice-LICENSE'),
        ('rime-essay', '054920de', 'LGPL-3.0', 'essay-LICENSE'),
        ('rime-stroke', 'bundled', 'LGPL-3.0', 'stroke-LICENSE'),
        ('rime-emoji', '39d23299', 'LGPL-3.0', 'rime-emoji-LICENSE'),
        ('rime-double-pinyin', '01a13287', 'GPL-3.0', 'rime-double-pinyin-LICENSE'),
        ('rime-wubi86', '152a0d3f', 'LGPL-3.0', 'wubi-LGPL-3.0.txt'),
        ('rime-wubi98', '0bc5b2b2', 'GPL-3.0', 'wubi-GPL-3.0.txt'),
        ('Rime Ice native lexicon', '88bf44d4', 'GPL-3.0', 'native-lexicon-RIME-LICENSE'),
        ('FrequencyWords English lexicon', '525f9b56', 'CC-BY-SA-4.0', 'native-lexicon-CC-BY-SA-4.0.txt'),
    ]
    for name, version, license, filename in native:
        add('native', name, version, license, 'build-mobile-rime.py / ime-assets.py', [(data / filename).read_text()])
    # OpenCC embeds these header-only dependencies in libopenless_rime.so.
    sources = data.parent / 'sources/opencc-ver.1.1.9/deps'
    darts = fetch('https://raw.githubusercontent.com/s-yata/darts-clone/87b71afd6cf784953e3c08f24c64203397f3b724/COPYING.md')
    rapid = (sources / 'rapidjson-1.1.0/rapidjson/rapidjson.h').read_text().split('#ifndef')[0]
    add('native', 'Darts-clone', '0.32', 'BSD-2-Clause', 'https://github.com/s-yata/darts-clone', [darts])
    add('native', 'RapidJSON', '1.1.0', 'MIT', 'https://github.com/Tencent/rapidjson', [rapid])
    for name, version, license, url in [
        ('sherpa-onnx', '1.13.8', 'Apache-2.0', 'https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v1.13.8/LICENSE'),
        ('ONNX Runtime', '1.28.2', 'MIT', 'https://raw.githubusercontent.com/microsoft/onnxruntime/v1.28.2/LICENSE'),
    ]:
        add('native', name, version, license, url, [fetch(url)])
    # Runtime bundled by the pinned Sherpa archive; upstream's transitive notices
    # cover statically linked components (Eigen, protobuf, etc.), not Gradle dependencies.
    add('native', 'ONNX Runtime third-party notices', '1.28.2', 'See component notices',
        'https://github.com/microsoft/onnxruntime/tree/v1.28.2',
        [fetch('https://raw.githubusercontent.com/microsoft/onnxruntime/v1.28.2/ThirdPartyNotices.txt')])
    add('native', 'SQLite', 'bundled by libsqlite3-sys', 'Public domain', 'https://sqlite.org/copyright.html',
        ['SQLite is in the public domain. https://sqlite.org/copyright.html'])
    ndk = Path(os.environ.get('ANDROID_NDK_HOME', str(data.parent / 'android-sdk/android-ndk-r26b')))
    libcxx = ndk / 'toolchains/llvm/prebuilt/linux-x86_64/NOTICE'
    if not libcxx.is_file():
        raise ValueError('Missing NDK libc++ license: ' + str(libcxx))
    add('native', 'LLVM libc++', 'NDK 26.1.10909125', 'Apache-2.0 WITH LLVM-exception',
        'https://libcxx.llvm.org/', [libcxx.read_text()])
    if (data / 'wanxiang-lts-zh-hans.gram').exists():
        add('native', 'Wanxiang LTS model', '0694dcca', 'See model license and scope',
            'https://github.com/amzxyz/rime-wanxiang-data',
            [(data / name).read_text() for name in ('wanxiang-LICENSE', 'wanxiang-LICENSE-SCOPE.md', 'wanxiang-NOTICE.md')])
    add('app', 'OpenLess', '', 'AGPL-3.0-only', 'https://github.com/Open-Less/openless', [(REPO / 'LICENSE').read_text()])
    result = dict(schemaVersion=1, target='aarch64-linux-android', entries=entries, notices=notices)
    serialized = json.dumps(result, ensure_ascii=False, indent=2) + '\n'
    if args.check:
        if args.output.read_text() != serialized:
            raise SystemExit('Android license catalog is stale; regenerate it')
    else:
        args.output.write_text(serialized)
    print(f'{len(entries)} entries, {len(notices)} deduplicated notices: {args.output}')


if __name__ == '__main__':
    main()
