# OpenLess Mobile Rime

[简体中文](README.zh.md)

Android and HarmonyOS share a Rime engine and offline dictionary data. [The build script](../../scripts/mobile/build-mobile-rime.py) pins librime and the public dictionary revisions. Standalone builds store dependencies and output under `$OPENLESS_CACHE_ROOT/mobile-rime`, or under `${XDG_CACHE_HOME:-$HOME/.cache}/openless/mobile-rime` by default. The build downloads public sources and dictionaries.

For Android staging, see the [Android build guide](../../docs/development/future-platforms.md#stage-native-libraries-and-assemble-an-apk). With the HarmonyOS toolchain configured, build the shared engine separately using `python3 scripts/mobile/build-mobile-rime.py harmony` from the repository root. The [HarmonyOS packaging workflow](../../docs/development/future-platforms.md#harmonyos) builds Rime if its dependencies are missing.

## Dictionaries and privacy

The current [Android host](../android/rust/src/lib.rs) reports cloud pinyin and public dictionary updates as unsupported. The keyboard keeps using its local dictionary. The network behavior below applies to hosts that implement those calls.

Ordinary input learns on the device. Android keyboard settings support personal dictionary export, merge import, and fuzzy pinyin. Export the dictionary separately before changing devices. Migration files and encrypted sync omit the dictionary. Reopen the input session after import, export, or redeployment.

Cloud candidates are off by default. If enabled, the request contains the current pinyin and apostrophe separators. Google receives the request. Surrounding text and personal dictionary entries stay on the device. Password fields and editors with unknown privacy status suppress requests on both platforms. Android also suppresses requests when the editor prohibits learning.

Automatic public dictionary updates are on by default. Turn them off in Android keyboard settings or HarmonyOS keyboard tools. Updates fetch public dictionary data and license files. Offline input and local learning work with cloud candidates off.

## License

[`rime_levers_api.h`](rime_levers_api.h) is the BSD-licensed header from librime 1.17.0. The librime installer exports `rime_api.h`. Keep the license files generated with the packaged Rime resources, including `librime-LICENSE` and the dictionary licenses.
