#!/usr/bin/env python3
"""Compile the exact production validator and small fixture file; no Android build.

Uses the already-installed Gradle distribution's Kotlin compiler. Never downloads
or rewrites a native library. The 300 MiB test is a bounded-memory generated stream.
"""
from pathlib import Path
import os
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ANDROID = HERE.parent
CACHE = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache'))
OUTPUT = CACHE / 'agent/scratch/android-native-host-metadata-fixtures'
OUTPUT.mkdir(parents=True, exist_ok=True)
compiler_home = os.environ.get('OPENLESS_KOTLIN_COMPILER_LIB')
if compiler_home:
    libs = Path(compiler_home)
else:
    candidates = sorted((CACHE / 'gradle/wrapper/dists/gradle-9.6.1-bin').glob('*/gradle-9.6.1/lib'))
    if len(candidates) != 1:
        raise SystemExit('Set OPENLESS_KOTLIN_COMPILER_LIB to the installed compiler lib directory; no download is performed')
    libs = candidates[0]
stdlib = list(libs.glob('kotlin-stdlib-[0-9]*.jar'))
if len(stdlib) != 1 or not list(libs.glob('kotlin-compiler-embeddable-*.jar')):
    raise SystemExit('Installed Kotlin compiler/stdlib unavailable; no download is performed')
java_home = os.environ.get('JAVA_HOME')
java = str(Path(java_home) / 'bin/java') if java_home else 'java'
source = (ANDROID / 'app/build.gradle.kts').read_text()
begin = '// BEGIN OPENLESS_NATIVE_HOST_METADATA_VALIDATOR'
end = '// END OPENLESS_NATIVE_HOST_METADATA_VALIDATOR'
if source.count(begin) != 1 or source.count(end) != 1:
    raise SystemExit('Production validator boundaries missing or duplicated')
production = source[source.index(begin):source.index(end)]
extracted = OUTPUT / 'ProductionNativeHostMetadata.kt'
extracted.write_text('import java.io.InputStream\nimport java.io.ByteArrayOutputStream\n' + production)
jar = OUTPUT / 'native-host-metadata-fixtures.jar'
subprocess.run([java, '-cp', str(libs / '*'), 'org.jetbrains.kotlin.cli.jvm.K2JVMCompiler',
                '-no-stdlib', '-no-reflect', '-jvm-target', '1.8',
                '-classpath', str(stdlib[0]), '-d', str(jar), str(extracted),
                str(HERE / 'native-host-metadata-fixtures.kt')], check=True)
if len(sys.argv) > 2:
    raise SystemExit('Optional single argument: current partial native library to reject')
subprocess.run([java, '-Xmx96m', '-cp', os.pathsep.join([str(jar), str(stdlib[0])]),
                'Native_host_metadata_fixturesKt', *sys.argv[1:]], check=True)
print(f'Fixture output: {OUTPUT}')
print('No APK or native payload was compiled, assembled or accepted for distribution.')
