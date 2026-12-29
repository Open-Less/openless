# OpenLess Mobile Rime

[English](README.md) | [简体中文](README.zh.md)

Builds use `scripts/mobile/build-mobile-rime.py`; dependencies, dictionaries, and build outputs default to `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/mobile-rime`. The engine version and input resource revision are pinned in the script; development builds neither download personal dictionaries nor upload keystroke data.

First build:

```bash
python3 scripts/mobile/build-mobile-rime.py harmony
python3 scripts/mobile/build-mobile-rime.py android --ndk /path/to/android-ndk
```

Android supports `--abi arm64-v8a|armeabi-v7a|x86|x86_64`. `--stage` requires an absolute directory and `rime_deployer`. It stages the ABI libraries in `jniLibs/` and keyboard data in `generatedAssets/` for the native Gradle payload check.
## Dictionaries and privacy

Ordinary input learns on-device. Android keyboard settings support personal dictionary export, merge import and fuzzy sounds. Back up the dictionary separately before changing devices. Migration files and encrypted sync omit it. Recreate input sessions after import, export or redeployment.

Cloud candidates are off by default. Enabling them sends current pinyin and separators to Google without surrounding text or the personal dictionary. Passwords, unknown privacy settings and fields that prohibit learning suppress requests. Offline input stays available.

Public dictionaries update automatically unless disabled in keyboard tools or settings. Updates fetch public tables and license files without sending keystrokes or personal entries. Offline dictionaries and learning work with cloud candidates disabled.

`rime_levers_api.h` comes verbatim from librime 1.17.0, whose installer exports only `rime_api.h`.
