#!/usr/bin/env python3
"""Build the same pinned librime for OHOS and Android, outside the checkout."""
import argparse
import concurrent.futures
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tarfile
import urllib.request

APP = Path(__file__).resolve().parents[1]
CACHE = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache')) / 'mobile-rime'
SOURCES = {
    'rime': ('rime/librime', '1.17.0'),
    # The octagram plugin lives under lotem, not the nonexistent rime/librime-octagram.
    'octagram': ('lotem/librime-octagram', '57d18b9f58e5284bd891d559f6bdd16cf60341e9'),
    'predict': ('rime/librime-predict', '920bd41ebf6f9bf6855d14fbe80212e54e749791'),
    'yaml': ('jbeder/yaml-cpp', '0.8.0'),
    'leveldb': ('google/leveldb', '1.23'),
    'opencc': ('BYVoid/OpenCC', 'ver.1.1.9'),
    'pinyin': ('rime/rime-pinyin-simp', '0c6861ef7420ee780270ca6d993d18d4101049d0'),
    'ice': ('iDvel/rime-ice', 'da1fbe602e38f26db846fa10120ee64c2b0324c0'),
    'essay': ('rime/rime-essay', '054920de4f54c9e5994276a96a4fc2a35cb51aa3'),
    'prelude': ('rime/rime-prelude', '082425ea0684bca36474415d4a0e8db9b016487e'),
}

REQUIRED_FILES = {
    'rime-1.17.0': ('CMakeLists.txt',),
    'octagram-57d18b9f58e5284bd891d559f6bdd16cf60341e9': ('CMakeLists.txt', 'src/octagram.cc', 'src/grammar_module.cc', 'LICENSE'),
    'yaml-0.8.0': ('CMakeLists.txt',),
    'leveldb-1.23': ('CMakeLists.txt',),
    'opencc-ver.1.1.9': ('CMakeLists.txt',),
    'pinyin-0c6861ef7420ee780270ca6d993d18d4101049d0': ('pinyin_simp.schema.yaml',),
    'ice-da1fbe602e38f26db846fa10120ee64c2b0324c0': ('rime_ice.dict.yaml', 'rime_ice.schema.yaml'),
    'essay-054920de4f54c9e5994276a96a4fc2a35cb51aa3': ('essay.txt', 'AUTHORS'),
    'prelude-082425ea0684bca36474415d4a0e8db9b016487e': ('default.yaml',),
    'boost-1.85.0': ('boost/core/detail/sp_thread_sleep.hpp',),
}

# Hash the complete archives, including data sources and transitive build inputs.
ARCHIVE_SHA256 = {
    'rime-1.17.0': 'a60274da5d8b8a7187e6c7e9ba5023334ed7bdd182535e93c4e96de8cf188377',
    'octagram-57d18b9f58e5284bd891d559f6bdd16cf60341e9': '7b9c77bcf17566b64204791b72cdb1b4471e22efec5eef9b79ca764ab99a1576',
    'predict-920bd41ebf6f9bf6855d14fbe80212e54e749791': '38b2f32254e1a35ac04dba376bc8999915c8fbdb35be489bffdf09079983400c',
    'yaml-0.8.0': 'fbe74bbdcee21d656715688706da3c8becfd946d92cd44705cc6098bb23b3a16',
    'leveldb-1.23': '9a37f8a6174f09bd622bc723b55881dc541cd50747cbd08831c2a82d620f6d76',
    'opencc-ver.1.1.9': 'ad4bcd8d87219a240a236d4a55c9decd2132a9436697d2882ead85c8939b0a99',
    'pinyin-0c6861ef7420ee780270ca6d993d18d4101049d0': '46f37114a7929ecc01003a236803c8b1e5198382e6a21f83fae036604a6b08bf',
    'ice-da1fbe602e38f26db846fa10120ee64c2b0324c0': '6e6c0e8c00b969690dbc8b394b0a8f8cb0ed3ad348297ad631de1790c693eebb',
    'essay-054920de4f54c9e5994276a96a4fc2a35cb51aa3': '3339b40aae91b0216d393aeccc6a8f7daad56a1f3a5e1ffcf464c80690d1b6ce',
    'prelude-082425ea0684bca36474415d4a0e8db9b016487e': '66239ba4745d54471e5ce5540b45e86ec663ff5dba004cb23c95531a3bdec00f',
    'boost-1.85.0': '7009fe1faa1697476bdc7027703a2badb84e849b7b0baad5086b087b971f8617',
}


def fetch(name, url, inventory=None):
    # Android/Harmony may build concurrently against the same external source cache.
    import fcntl
    lock = CACHE / 'locks' / (name + '.lock')
    lock.parent.mkdir(parents=True, exist_ok=True)
    with lock.open('w') as stream:
        fcntl.flock(stream, fcntl.LOCK_EX)
        return fetch_locked(name, url, inventory)


def tree_mismatch(dest, relative, reason):
    print(f'Source tree mismatch {dest.name}/{relative}: {reason}', flush=True)
    return False


def source_matches_archive(dest, archive, inventory=None):
    """Bind every reused byte/path to the verified archive, not a cached manifest."""
    if not dest.is_dir() or dest.is_symlink():
        return tree_mismatch(dest, '.', 'expected directory')
    expected = {}
    with tarfile.open(archive) as tar:
        # Read in archive order; getmembers() first would decompress Boost twice.
        for member in tar:
            parts = Path(member.name).parts
            if not parts or Path(member.name).is_absolute() or '..' in parts:
                raise RuntimeError('Unsafe archive path: ' + member.name)
            if not (member.isfile() or member.isdir()):
                raise RuntimeError('Unsafe archive member: ' + member.name)
            if member.isfile():
                relative = Path(*parts[1:])
                if not relative.parts or relative in expected:
                    raise RuntimeError('Invalid archive entry: ' + member.name)
                with tar.extractfile(member) as stream:
                    expected[relative] = hashlib.file_digest(stream, 'sha256').hexdigest()
    if not tree_matches(dest, expected):
        return False
    if inventory is not None:
        inventory.update(expected)
    return True


def tree_matches(dest, expected, *, isolated=False, plugin=None):
    if dest.is_symlink() or (dest.exists() and not dest.is_dir()):
        return tree_mismatch(dest, '.', 'expected directory')
    if not dest.exists():  # normal cold build
        return False
    actual = set()
    for path in dest.rglob('*'):
        relative = path.relative_to(dest)
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode):
            if plugin and path == dest / 'plugins/octagram' and path.readlink() == plugin:
                continue
            return tree_mismatch(dest, relative, 'unexpected symlink')
        if stat.S_ISDIR(info.st_mode):
            if relative in expected:
                return tree_mismatch(dest, relative, 'expected file, found directory')
            continue
        if not stat.S_ISREG(info.st_mode):
            return tree_mismatch(dest, relative, 'unexpected file type')
        if relative not in expected:
            return tree_mismatch(dest, relative, 'unexpected file')
        if isolated and info.st_nlink != 1:
            return tree_mismatch(dest, relative, 'unexpected hard link')
        actual.add(relative)
        with path.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != expected[relative]:
                return tree_mismatch(dest, relative, 'SHA-256 mismatch')
    if len(actual) != len(expected):
        missing = next(path for path in expected if path not in actual)
        return tree_mismatch(dest, missing, 'missing file')
    return True


def fetch_locked(name, url, inventory=None):
    dest = CACHE / 'sources' / name
    archive = CACHE / 'downloads' / (name + '.tar.gz')
    def complete():
        if not dest.exists():
            return False
        for relative in REQUIRED_FILES.get(name, ()):
            path = dest / relative
            if not path.is_file():
                return tree_mismatch(dest, relative, 'expected file' if path.exists() else 'missing file')
        return True

    digest = ARCHIVE_SHA256[name]
    if digest and archive.is_file():
        with archive.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != digest:
                raise RuntimeError('Rime archive SHA-256 mismatch: ' + name)
    archive.parent.mkdir(parents=True, exist_ok=True)
    if not archive.exists():
        print('Download ' + name, flush=True)
        temporary = archive.with_suffix('.partial')
        with urllib.request.urlopen(url, timeout=120) as response, temporary.open('wb') as output:
            shutil.copyfileobj(response, output)
        if digest:
            with temporary.open('rb') as stream:
                if hashlib.file_digest(stream, 'sha256').hexdigest() != digest:
                    temporary.unlink()
                    raise RuntimeError('Rime archive SHA-256 mismatch: ' + name)
        temporary.rename(archive)
    if complete() and source_matches_archive(dest, archive, inventory):
        return dest
    if dest.is_symlink():
        dest.unlink()
    elif dest.exists():
        print('Repair unverified source tree ' + name, flush=True)
        shutil.rmtree(dest)
    unpack = CACHE / 'sources' / (name + '-unpack')
    if unpack.exists():
        shutil.rmtree(unpack)
    unpack.mkdir(parents=True, exist_ok=True)
    with tarfile.open(archive) as tar:
        root = os.path.realpath(unpack)
        for member in tar.getmembers():
            target = os.path.realpath(os.path.join(root, member.name))
            if (Path(member.name).is_absolute() or '..' in Path(member.name).parts or
                    os.path.commonpath((root, target)) != root):
                raise RuntimeError('Unsafe archive path: ' + member.name)
            if not (member.isfile() or member.isdir()):
                raise RuntimeError('Unsafe archive member: ' + member.name)
        if sys.version_info >= (3, 12):
            tar.extractall(unpack, filter='data')
        else:
            tar.extractall(unpack)
    roots = list(unpack.iterdir())
    if len(roots) != 1:
        raise RuntimeError('Unexpected archive structure: ' + name)
    roots[0].rename(dest)
    unpack.rmdir()
    if not complete() or not source_matches_archive(dest, archive, inventory):
        print('Repair incomplete ' + name, flush=True)
        shutil.rmtree(dest)
        archive.unlink(missing_ok=True)
        raise RuntimeError('Incomplete Rime source archive: ' + name)
    return dest

def patch_octagram(original):
    if 'language.empty() || !GetDb(language)' not in original:
        needle = '  return new Octagram(config, this);'
        if original.count(needle) != 1:
            raise RuntimeError('Unexpected pinned octagram source; cannot apply fallback guard')
        return original.replace(needle,
            '  string language;\n'
            '  if (!config || !config->GetString("grammar/language", &language) ||\n'
            '      language.empty() || !GetDb(language)) return nullptr;\n' + needle)
    return original


def patch_boost(original):
    if '&& !defined(__OHOS__)' in original:
        return original
    needle = 'defined(BOOST_HAS_PTHREADS) && !defined(__ANDROID__)'
    return original.replace(needle, needle + ' && !defined(__OHOS__)')


def verified_work_source(original, working, inventory, patch=None, plugin=None):
    """Reuse only an exact copy of this run's verified inputs plus local patches."""
    if patch:
        relative, transform = patch
        patched = transform((original / relative).read_text()).encode()
        inventory[Path(relative)] = hashlib.sha256(patched).hexdigest()
    if tree_matches(working, inventory, isolated=True, plugin=plugin):
        return working
    if working.is_symlink() or working.is_file():
        working.unlink()
    elif working.exists():
        shutil.rmtree(working)
    shutil.copytree(original, working)
    if patch:
        (working / relative).write_bytes(patched)
    return working


def run(*args):
    subprocess.run([str(x) for x in args], check=True)

def build_prediction_data(src, boost, rime_build, data):
    root = CACHE / 'build-predict-host'
    root.mkdir(exist_ok=True)
    executable = root / ('build_predict.exe' if os.name == 'nt' else 'build_predict')
    rime = src['rime']
    predict = src['predict']
    marisa = src['opencc'] / 'deps/marisa-0.2.6'
    run(os.environ.get('CXX_FOR_BUILD', 'c++'), '-std=c++17', '-O2', '-pthread',
        *('-I' + str(path) for path in [boost, rime / 'include', rime / 'src', rime_build / 'src',
                                       predict / 'src', marisa / 'include', marisa / 'lib']),
        predict / 'tools/build_predict.cc', predict / 'src/predict_db.cc',
        rime / 'src/rime/dict/mapped_file.cc', rime / 'src/rime/dict/string_table.cc',
        *sorted((marisa / 'lib').rglob('*.cc')), '-o', executable)
    counts = {}
    with (src['ice'] / 'cn_dicts/base.dict.yaml').open(encoding='utf-8') as corpus:
        for line in corpus:
            if line.strip() == '...':
                break
        for line in corpus:
            fields = line.rstrip('\r\n').split('\t')
            if len(fields) != 3 or not fields[2].isascii() or not fields[2].isdigit():
                continue
            phrase, weight = fields[0], int(fields[2])
            if weight < 10_000 or not phrase or any(c.isspace() for c in phrase):
                continue
            for i in range(max(1, len(phrase) - 4), min(9, len(phrase))):
                entries = counts.setdefault(phrase[:i], {})
                suffix = phrase[i:]
                entries[suffix] = max(weight, entries.get(suffix, 0))
    temporary = root / 'predict.db'
    temporary.unlink(missing_ok=True)
    with subprocess.Popen([str(executable), str(temporary)], stdin=subprocess.PIPE, encoding='utf-8') as process:
        with process.stdin as stream:
            for prefix, entries in sorted(counts.items()):
                for suffix, weight in sorted(entries.items(), key=lambda item: (-item[1], item[0]))[:32]:
                    stream.write(f'{prefix}\t{suffix}\t{weight}\n')
        if process.wait():
            raise RuntimeError('Failed to build Rime prediction DB')
    shutil.copy2(temporary, data / 'predict.db')
    shutil.copy2(predict / 'LICENSE', data / 'librime-predict-LICENSE')


def stage_cache_inventory(cache):
    """Hash every artifact; reject links and non-file entries rather than follow them."""
    inventory = {}
    for path in sorted(cache.rglob('*')):
        relative = path.relative_to(cache).as_posix()
        if path.is_symlink():
            raise ValueError('symlink in stage cache: ' + relative)
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError('non-file in stage cache: ' + relative)
        if relative == 'artifact-sha256.json':
            continue
        digest = hashlib.sha256()
        with path.open('rb') as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b''):
                digest.update(chunk)
        inventory[relative] = digest.hexdigest()
    return inventory


def write_stage_cache_inventory(cache):
    (cache / 'artifact-sha256.json').write_text(
        json.dumps(stage_cache_inventory(cache), sort_keys=True), encoding='utf-8')


def valid_stage_cache(cache):
    try:
        manifest = cache / 'artifact-sha256.json'
        if manifest.is_symlink():
            return False
        expected = json.loads(manifest.read_text(encoding='utf-8'))
        return bool(expected) and expected == stage_cache_inventory(cache)
    except (OSError, ValueError):
        return False


def stage_android_rime(opts, root, library, data):
    destination = APP / 'src-tauri/gen/android/app/src/main'
    if not destination.exists():
        raise RuntimeError('Run tauri android init before staging Rime Android assets')
    libraries = destination / ('jniLibs/' + opts.abi)
    libraries.mkdir(parents=True, exist_ok=True)
    shutil.copy2(library, libraries)
    triple = {'arm64-v8a':'aarch64-linux-android', 'armeabi-v7a':'arm-linux-androideabi', 'x86':'i686-linux-android', 'x86_64':'x86_64-linux-android'}[opts.abi]
    stl = list((Path(opts.ndk) / 'toolchains/llvm/prebuilt').glob('*/sysroot/usr/lib/' + triple + '/libc++_shared.so'))
    if not stl:
        raise RuntimeError('Android libc++_shared.so missing')
    shutil.copy2(stl[0], libraries)
    packaged = destination / 'assets/rime'
    if packaged.exists():
        shutil.rmtree(packaged)
    shutil.copytree(data, packaged)
    deployer = shutil.which('rime_deployer')
    if deployer:
        pre_user = root / 'prebuilt-user'
        if pre_user.exists():
            shutil.rmtree(pre_user)
        pre_user.mkdir(parents=True, exist_ok=True)
        (pre_user / 'default.custom.yaml').write_text(
            'patch:\n  schema_list:\n    - schema: openless_pinyin_learning\n'
            '    - schema: openless_pinyin_private\n    - schema: pinyin_simp\n'
            '  menu/page_size: 8\n',
            encoding='utf-8',
        )
        run(deployer, '--build', pre_user, data)
        prebuilt_dest = destination / 'assets/rime-prebuilt'
        if prebuilt_dest.exists():
            shutil.rmtree(prebuilt_dest)
        shutil.copytree(pre_user / 'build', prebuilt_dest)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('platform', choices=['harmony', 'android'])
    parser.add_argument('--ndk', default=os.environ.get('ANDROID_NDK_HOME'))
    parser.add_argument('--jobs', type=int, default=2)
    parser.add_argument('--abi', choices=['arm64-v8a', 'armeabi-v7a', 'x86', 'x86_64'], default='arm64-v8a')
    parser.add_argument('--wanxiang', action='store_true', help='Package the optional verified 382 MB LTS grammar model')
    parser.add_argument('--stage', action='store_true', help='Stage JNI and data into the generated Android app')
    opts = parser.parse_args()
    cache_key = hashlib.sha256(Path(__file__).read_bytes() +
        (APP / 'scripts/ime-assets.py').read_bytes() +
        (APP / 'mobile-ime/rime_engine.cpp').read_bytes() +
        (APP / 'mobile-ime/CMakeLists.txt').read_bytes() +
        str(opts.wanxiang).encode()).hexdigest()
    root = CACHE / opts.platform
    stage_cache = None
    if opts.platform == 'android':
        root = root / opts.abi
        if not opts.ndk:
            parser.error('Android requires --ndk or ANDROID_NDK_HOME')
        # The workflow keys this directory on the ABI, NDK and complete Rime inputs.
        stage_cache_root = os.environ.get('OPENLESS_ANDROID_RIME_STAGE_CACHE')
        if opts.stage and stage_cache_root:
            stage_cache = Path(stage_cache_root) / opts.abi
            library = stage_cache / 'libopenless_rime.so'
            data = stage_cache / 'data'
            wubi_files = ('openless_wubi86.schema.yaml', 'openless_wubi98.schema.yaml',
                          'wubi86.dict.yaml', 'wubi98.dict.yaml', 'wubi-GPL-3.0.txt',
                          'wubi-LGPL-3.0.txt', 'zh.tsv', 'en.tsv')
            marker = stage_cache / 'upstream-cache-key'
            if (valid_stage_cache(stage_cache)
                    and marker.is_file() and marker.read_text() == cache_key
                    and library.is_file() and (data / 'manifest.json').is_file()
                    and all((data / name).is_file() for name in wubi_files)):
                print('Reusing cached Android Rime JNI and data: ' + opts.abi, flush=True)
                stage_android_rime(opts, root, library, data)
                return

    toolchain = Path(os.environ.get('OPENLESS_HARMONY_TOOLCHAIN', Path.home() / '.local/share/harmony/current'))
    cmake = toolchain / 'sdk/default/openharmony/native/build-tools/cmake/bin/cmake'
    if not cmake.exists():
        cmake = Path(shutil.which('cmake') or 'cmake')
    if opts.platform == 'harmony':
        cross = ['-DCMAKE_TOOLCHAIN_FILE=' + str(toolchain / 'sdk/default/openharmony/native/build/cmake/ohos.toolchain.cmake'),
                 '-DOHOS_ARCH=arm64-v8a', '-DOHOS_PLATFORM=OHOS', '-DOHOS_STL=c++_shared',
                 '-DOHOS_COMPATIBLE_SDK_VERSION=23']
    else:
        cross = ['-DCMAKE_TOOLCHAIN_FILE=' + str(Path(opts.ndk) / 'build/cmake/android.toolchain.cmake'),
                 '-DANDROID_ABI=' + opts.abi, '-DANDROID_PLATFORM=android-24', '-DANDROID_STL=c++_shared']
    CACHE.mkdir(parents=True, exist_ok=True)
    inventories = {name: {} for name in ('rime', 'octagram', 'boost')}
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futures = {name: pool.submit(fetch, name + '-' + ref, f'https://codeload.github.com/{repo}/tar.gz/{ref}',
                                     inventories.get(name))
                   for name, (repo, ref) in SOURCES.items()}
        boost_future = pool.submit(fetch, 'boost-1.85.0', 'https://archives.boost.io/release/1.85.0/source/boost_1_85_0.tar.bz2',
                                   inventories['boost'])
        src = {name: future.result() for name, future in futures.items()}
        boost = boost_future.result()
    # Preserve mtimes for incremental builds without trusting any cached manifest.
    work_sources = root / 'verified-work-sources'
    if work_sources.is_symlink():
        raise RuntimeError('Refusing linked work source directory: ' + str(work_sources))
    src['octagram'] = verified_work_source(src['octagram'], work_sources / 'octagram',
        inventories['octagram'], ('src/octagram.cc', patch_octagram))
    src['rime'] = verified_work_source(src['rime'], work_sources / 'rime',
        inventories['rime'], plugin=src['octagram'])
    boost = verified_work_source(boost, work_sources / 'boost', inventories['boost'],
        ('boost/core/detail/sp_thread_sleep.hpp', patch_boost))
    del inventories
    prefix = root / 'install'
    (prefix / 'lib').mkdir(parents=True, exist_ok=True)
    (prefix / 'include').mkdir(exist_ok=True)
    common = cross + ['-DCMAKE_BUILD_TYPE=Release', '-DCMAKE_POSITION_INDEPENDENT_CODE=ON',
                      '-DCMAKE_POLICY_VERSION_MINIMUM=3.5', '-DBUILD_SHARED_LIBS=OFF',
                      '-DCMAKE_INSTALL_PREFIX=' + str(prefix),
                      '-DCMAKE_PREFIX_PATH=' + str(prefix)]

    def build(name, extra, target=None, install=True):
        directory = root / ('build-' + name)
        cache = directory / 'CMakeCache.txt'
        if cache.is_file():
            home = next((line.split('=', 1)[1] for line in cache.read_text().splitlines()
                         if line.startswith('CMAKE_HOME_DIRECTORY:INTERNAL=')), None)
            if home is not None and Path(home).resolve() != src[name].resolve():
                # Old caches referenced the shared source tree; isolated verified
                # work sources must never reuse that generated build graph.
                shutil.rmtree(directory)
        configure = [cmake, '-S', src[name], '-B', directory, *common, *extra]
        if name == 'rime':
            # Ignore ambient RIME_PLUGINS; exactly the pinned static plugin is required.
            configure = [cmake, '-E', 'env', 'RIME_PLUGINS=octagram', *configure]
        run(*configure)
        command = [cmake, '--build', directory, '--parallel', opts.jobs]
        if target:
            command += ['--target', target]
        run(*command)
        if install:
            run(cmake, '--install', directory)
        return directory

    build('yaml', ['-DYAML_CPP_BUILD_TESTS=OFF', '-DYAML_CPP_BUILD_TOOLS=OFF'])
    build('leveldb', ['-DLEVELDB_BUILD_TESTS=OFF', '-DLEVELDB_BUILD_BENCHMARKS=OFF', '-DCMAKE_CXX_FLAGS=-Wno-unused-command-line-argument'])
    directory = build('opencc', ['-DENABLE_GTEST=OFF', '-DENABLE_BENCHMARK=OFF'], 'libopencc', False)
    for name in ['libopencc.a', 'libmarisa.a']:
        matches = list(directory.rglob(name))
        if not matches:
            raise RuntimeError('Missing dependency ' + name)
        shutil.copy2(matches[0], prefix / 'lib' / name)
    headers = prefix / 'include/opencc'
    headers.mkdir(exist_ok=True)
    for path in list((src['opencc'] / 'src').glob('*.h')) + list((src['opencc'] / 'src').glob('*.hpp')):
        shutil.copy2(path, headers / path.name)
    for path in directory.rglob('opencc_export.h'):
        shutil.copy2(path, headers / path.name)
    marisa_headers = src['opencc'] / 'deps/marisa-0.2.6/include'
    shutil.copytree(marisa_headers, prefix / 'include', dirs_exist_ok=True)
    # Keep legacy/no-model schemas on librime's original syllable-graph strategy.
    # Upstream otherwise constructs a grammar even without grammar/language.
    import fcntl
    with (CACHE / 'locks/octagram-integration.lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        plugin = src['rime'] / 'plugins/octagram'
        if plugin.is_symlink() and plugin.resolve() != src['octagram'].resolve():
            plugin.unlink()
        if not plugin.exists():
            plugin.symlink_to(src['octagram'], target_is_directory=True)
        if plugin.resolve() != src['octagram'].resolve():
            raise RuntimeError('Unexpected unpinned octagram plugin directory')
    directory = build('rime', ['-DBUILD_TOOLS=OFF', '-DBUILD_MERGED_PLUGINS=ON', '-DBUILD_SHARED_LIBS=OFF', '-DBUILD_STATIC=ON', '-DBUILD_TEST=OFF',
                             '-DBUILD_DATA=OFF', '-DENABLE_LOGGING=OFF', '-DENABLE_EXTERNAL_PLUGINS=OFF',
                             '-DCMAKE_CXX_FLAGS=-D__OHOS__' if opts.platform == 'harmony' else '-DCMAKE_CXX_FLAGS=',
                             '-DBOOST_ROOT=' + str(boost), '-DBoost_INCLUDE_DIR=' + str(boost),
                             '-DYamlCpp_INCLUDE_PATH=' + str(prefix / 'include'), '-DYamlCpp_NEW_API=' + str(prefix / 'include'), '-DYamlCpp_LIBRARY=' + str(prefix / 'lib/libyaml-cpp.a'),
                             '-DLevelDb_INCLUDE_PATH=' + str(prefix / 'include'), '-DLevelDb_LIBRARY=' + str(prefix / 'lib/libleveldb.a'),
                             '-DMarisa_INCLUDE_PATH=' + str(prefix / 'include'), '-DMarisa_LIBRARY=' + str(prefix / 'lib/libmarisa.a'),
                             '-DOpencc_INCLUDE_PATH=' + str(prefix / 'include'), '-DOpencc_LIBRARY=' + str(prefix / 'lib/libopencc.a')], 'rime-static', False)
    shutil.copy2(directory / 'lib/librime.a', prefix / 'lib/librime.a')
    (prefix / 'openless-octagram.enabled').write_text(SOURCES['octagram'][1] + '\n')
    shutil.copy2(src['rime'] / 'src/rime_api.h', prefix / 'include/rime_api.h')
    data = CACHE / ('data-android' if opts.platform == 'android' else 'data')
    data.mkdir(exist_ok=True)
    build_prediction_data(src, boost, directory, data)
    shutil.copy2(src['octagram'] / 'LICENSE', data / 'librime-octagram-LICENSE')
    (data / 'librime-octagram-NOTICE').write_text(
        'Source: https://github.com/lotem/librime-octagram/tree/' + SOURCES['octagram'][1] + '\n'
        'Archive SHA-256: ' + ARCHIVE_SHA256['octagram-' + SOURCES['octagram'][1]] + '\n'
        'OpenLess modification: Create returns nullptr without a configured, loadable grammar.\n'
        'This preserves librime frequency-only decoding for legacy/no-model schemas.\n', encoding='utf-8')
    # Native Harmony CMake consumes pinned dependency paths from the installed prefix;
    # do not rely on hard-coded cache layout or silently compile without predict.db.
    (prefix / 'openless-predict.cmake').write_text('\n'.join(
        f'set({name} "{str(path).replace(chr(92), chr(47))}")' for name, path in [
            ('OPENLESS_PREDICT_SOURCE', src['predict']), ('OPENLESS_RIME_SOURCE', src['rime']),
            ('OPENLESS_RIME_BUILD', directory), ('OPENLESS_BOOST_SOURCE', boost)]
    ) + '\n')
    for name in ['pinyin', 'prelude']:
        for path in src[name].glob('*.yaml'):
            shutil.copy2(path, data / path.name)
        for filename in ['LICENSE', 'LICENSE.txt', 'COPYING']:
            if (src[name] / filename).exists():
                shutil.copy2(src[name] / filename, data / (name + '-' + filename))
    spec = importlib.util.spec_from_file_location('ime_assets', APP / 'scripts/ime-assets.py')
    assets = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(assets)
    assets.stage_upstreams(data, opts.wanxiang)
    assets.stage_wubi(data)
    assets.generate_lexicon(data)
    # Only small private schemas and attribution remain in the checkout.
    for path in (APP / 'mobile-ime/wubi').iterdir():
        if path.is_file():
            name = path.name if path.suffix == '.yaml' else 'wubi-' + path.name
            shutil.copy2(path, data / name)
    shutil.copy2(APP / 'third_party/rime-stroke/stroke.dict.yaml', data / 'stroke.dict.yaml')
    (data / 'stroke.schema.yaml').write_text(
        'schema:\n  schema_id: stroke\n  name: 笔画\n'
        'engine:\n  processors: [speller, selector, navigator, express_editor]\n'
        '  segmentors: [abc_segmentor, fallback_segmentor]\n'
        '  translators: [table_translator]\n  filters: [uniquifier]\n'
        'speller:\n  alphabet: hspnz\n'
        'translator:\n  dictionary: stroke\n  enable_completion: true\n  enable_user_dict: false\n',
        encoding='utf-8',
    )
    (data / 'default.custom.yaml').write_text(
        'patch:\n'
        '  schema_list:\n'
        '    - schema: pinyin_simp\n'
        '    - schema: stroke\n'
        '    - schema: melt_eng\n'
        '  menu/page_size: 8\n',
        encoding='utf-8',
    )
    ice = src['ice']
    notice = '# OpenLess modification (2026-10-17): flattened import names for mobile assets.\n'
    dictionary = notice + (ice / 'rime_ice.dict.yaml').read_text()
    for table in ['8105', 'base', 'ext', 'tencent', 'others']:
        dictionary = dictionary.replace('cn_dicts/' + table, 'ice_' + table)
        content = (ice / 'cn_dicts' / (table + '.dict.yaml')).read_text()
        content = content.replace('name: ' + table, 'name: ice_' + table, 1)
        content = content.replace('name: cn_dicts/' + table, 'name: ice_' + table, 1)
        (data / ('ice_' + table + '.dict.yaml')).write_text(notice + content)
    (data / 'rime_ice.dict.yaml').write_text(dictionary)
    shutil.copy2(ice / 'melt_eng.schema.yaml', data / 'melt_eng.schema.yaml')
    melt = (ice / 'melt_eng.dict.yaml').read_text(encoding='utf-8').replace('en_dicts/', 'melt_')
    (data / 'melt_eng.dict.yaml').write_text(melt, encoding='utf-8')
    for path in (ice / 'en_dicts').glob('*.dict.yaml'):
        table = path.name.removesuffix('.dict.yaml')
        content = path.read_text(encoding='utf-8').replace(f'name: {table}', f'name: melt_{table}', 1)
        (data / ('melt_' + path.name)).write_text(content, encoding='utf-8')
    if opts.platform == 'android':
        (data / 'openless-mobile-assets-v2').write_text('2\n', encoding='utf-8')
    shutil.copy2(ice / 'LICENSE', data / 'rime-ice-LICENSE')
    shutil.copy2(src['essay'] / 'essay.txt', data / 'essay.txt')
    shutil.copy2(src['essay'] / 'LICENSE', data / 'essay-LICENSE')
    shutil.copy2(src['essay'] / 'AUTHORS', data / 'essay-AUTHORS')
    base_schema = (data / 'pinyin_simp.schema.yaml').read_text()
    import re
    ice_schema = (ice / 'rime_ice.schema.yaml').read_text()
    speller = ice_schema[ice_schema.index('\nspeller:') + 1:]
    base_schema = re.sub(r'(?ms)^speller:\n.*?(?=^translator:)', lambda _: speller + '\n', base_schema)
    base_schema = base_schema.replace('  dictionary: pinyin_simp', '  dictionary: rime_ice')
    base_schema = base_schema.replace('\ntranslator:\n', '\ntranslator:\n  enable_word_completion: true\n')
    base_schema = base_schema.replace('  segmentors:', '  filters: [uniquifier]\n  segmentors:')
    # Public dictionary selection validates this existing Ice identity; the independent
    # upstream lock/notice files version the optional assets without changing that path.
    (data / 'openless-data-version.txt').write_text('ice-da1fbe60-v1\n')
    learning = base_schema.replace('schema_id: pinyin_simp', 'schema_id: openless_pinyin_learning')
    learning = learning.replace('\ntranslator:\n', '\ntranslator:\n  enable_user_dict: true\n  user_dict: pinyin_simp\n  enable_sentence: true\n  enable_completion: true\n')
    (data / 'openless_pinyin_learning.schema.yaml').write_text(learning)
    private = base_schema.replace('schema_id: pinyin_simp', 'schema_id: openless_pinyin_private')
    private = private.replace('\ntranslator:\n', '\ntranslator:\n  enable_user_dict: false\n  contextual_suggestions: false\n')
    (data / 'openless_pinyin_private.schema.yaml').write_text(private)
    (data / 'manifest.json').write_text(json.dumps([p.name for p in data.iterdir() if p.is_file() and p.name != 'manifest.json']))
    shutil.copy2(APP / 'third_party/rime-stroke/LICENSE', data / 'stroke-LICENSE')
    shutil.copy2(src['rime'] / 'LICENSE', data / 'librime-LICENSE')
    for name, path in [('boost', boost / 'LICENSE_1_0.txt'),
                       ('yaml-cpp', src['yaml'] / 'LICENSE'),
                       ('leveldb', src['leveldb'] / 'LICENSE'),
                       ('opencc', src['opencc'] / 'LICENSE'),
                       ('marisa', src['opencc'] / 'deps/marisa-0.2.6/COPYING.md')]:
        if not path.is_file():
            raise RuntimeError('Dependency license missing: ' + str(path))
        shutil.copy2(path, data / (name + '-LICENSE'))
    (data / 'manifest.json').write_text(json.dumps([p.name for p in data.iterdir() if p.is_file() and p.name != 'manifest.json']))
    (CACHE / 'sources.json').write_text(json.dumps(SOURCES, indent=2) + '\n')
    print('Rime prefix: ' + str(prefix), flush=True)
    print('Rime data: ' + str(data), flush=True)
    if opts.platform == 'android':
        checkout_key = hashlib.sha256(str(APP).encode('utf-8')).hexdigest()[:12]
        bridge = root / ('build-bridge-' + checkout_key)
        run(cmake, '-S', APP / 'mobile-ime', '-B', bridge, *common,
            '-DOPENLESS_RIME_PREFIX=' + str(prefix),
            '-DOPENLESS_PREDICT_SOURCE=' + str(src['predict']),
            '-DOPENLESS_RIME_SOURCE=' + str(src['rime']),
            '-DOPENLESS_RIME_BUILD=' + str(directory), '-DOPENLESS_BOOST_SOURCE=' + str(boost))
        run(cmake, '--build', bridge, '--parallel', opts.jobs)
        if not opts.stage:
            print('Android JNI: ' + str(bridge / 'libopenless_rime.so'), flush=True)
            return
        library = bridge / 'libopenless_rime.so'
        stage_android_rime(opts, root, library, data)
        if stage_cache:
            if stage_cache.exists():
                shutil.rmtree(stage_cache)
            stage_cache.mkdir(parents=True, exist_ok=True)
            shutil.copytree(data, stage_cache / 'data')
            shutil.copy2(library, stage_cache)
            (stage_cache / 'upstream-cache-key').write_text(cache_key)
            write_stage_cache_inventory(stage_cache)

if __name__ == '__main__':
    main()
