# Memory-constrained native Android development

User requested this mode on 2026-11-28 after observing memory pressure. At inspection the host had31GiB physical RAM, about1GiB available, and no swap. Do not launch concurrent large builds or additional agent work just to maximize throughput.

## Required operating policy

- Run only ONE of Gradle, Cargo compilation/linking, or an SDK/compiler probe at a time in this session.
- Before launching a large build, check `/proc/meminfo` MemAvailable. If below4GiB, defer the build and perform source-bound review instead. Do not label deferred tests as passed.
- Do not stop other sessions' processes, virtual machines, editors, user terminals or system services. If stopping this session's builds, verify their actual cwd/command/log identity before sending a signal; persisted job IDs may not survive a Host restart.
- Do not enable swap, change kernel memory tuning or clear global caches without explicit user authorization.
- No extra subagent runs while memory is tight. Completed agents stay inactive.

## Native Gradle defaults

The standalone Android project limits Gradle heap to1024MiB, workers to1, parallel execution off and Kotlin compiler execution in-process (no separate Kotlin daemon heap). Unit tests use one fork and1024MiB heap by default; `-PopenlessTestMaxHeap=...` is an explicit override, not a reason to increase memory automatically.

These new heap limits still need an actual low-memory regression. Prior completed tests were run with the previous heap settings. If a legitimate suite needs more heap, run a scoped subset at a time, investigate retained memory, and do not weaken assertions or retry unlimited concurrent builds.

## Cargo execution

Use `CARGO_BUILD_JOBS=1`. Run tests with `-- --test-threads=1` when memory is tight. Do not change debug/profile features merely to create a full cache-invalidating rebuild under pressure. Actual Android link and JVM regression remain separate serial steps.

## Preserved evidence before these limits

- `/data-win/openless-cache/agent/scratch/native-overlay-review-fixes-full-jvm.log`: complete full-suite command finished successfully; XML51suites/430tests/0failures/errors/skipped.
- `/data-win/openless-cache/agent/scratch/native-overlay-review-fixes-android-link.log`:135unit+3integration tests passed, Android check and link finished.
- `/data-win/openless-cache/agent/scratch/native-review-tests-before-memory-limits.json`: actual XML totals saved before subsequent testing.

## Bounded settings verification after these limits

A serial, isolated Kotlin2.2.10 probe compiled the actual settings DTO plus five pure JUnit tests with a256MiB heap, then ran the tests in a separate64MiB-heap JVM after the compiler exited: **5 tests passed**. The actual retention editor was separately type-checked with a256MiB heap against Android37 and the previously compiled native module, using Kotlin friend paths for internal View helpers. No Gradle daemon, Cargo, subagent, phone or JNI ran alongside either probe. Logs: `/data-win/openless-cache/agent/scratch/native-settings-low-memory-probe/probe.log` and `ui-typecheck.log`.

This scoped evidence does NOT validate the new full-Gradle heap configuration, the whole APK, Activity/Robolectric interactions of the new editor, or on-device behavior. Those remain serial follow-up checks when memory is available.

These are compilation/local-injected-test results only, not phone/FGS/ASR/editor/OEM acceptance. Distribution readiness staysfalse. Main migration goal remains incomplete.
