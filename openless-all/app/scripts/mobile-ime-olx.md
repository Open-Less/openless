# Offline mobile OLX1 packaging

`build-mobile-ime-olx.py` compiles exactly `base.olx`, `characters.olx` and
`english.olx` using `ime-native.py`. The source URLs, commit and SHA-256 values
come from `ime-native-sources.json`. All three are Rime Ice GPL-3.0 data from
https://github.com/iDvel/rime-ice at commit
`88bf44d41b4f33ed2578b896e9d9606b572f7592`.

## Preparing and running an offline build

Provision the exact pinned source bytes before building. Set
`OPENLESS_IME_OLX_SOURCE_DIR` to a local directory containing `base.yaml`,
`characters.yaml` and `english.yaml`. These correspond to upstream
`cn_dicts/base.dict.yaml`, `cn_dicts/8105.dict.yaml` and
`en_dicts/en.dict.yaml`. Alternatively provision the SHA-addressed cache under
`$OPENLESS_CACHE_ROOT/ime-assets/<sha256>/`, using filenames `base.yaml`,
`8105.yaml` and `en.dict.yaml` respectively. The default cache root is
`/data-win/openless-cache`.

Run `python3 openless-all/app/scripts/build-mobile-ime-olx.py --output /tmp/ime-assets`.
Use `--source-dir DIRECTORY` to override the environment for a standalone run.
Missing or mismatched inputs fail the build without downloading anything.
Only these three sources are read. THUOCL domain packs, hot snapshots, optional
technology overlays and language models are excluded from this hook.
The surrounding existing Rime build retains its existing dependency acquisition.
Cargo and runtime do not invoke this compiler or fetch dictionaries.

Android staging invokes the hook after copying Rime data, including JNI cache hits,
into `src-tauri/gen/android/app/src/main/assets/rime`. Harmony invokes it in the
external generated project at `entry/src/main/resources/rawfile/rime` before HAP
assembly. The regenerated sorted `manifest.json` includes every staged notice and
source. Android enumerates packaged files and Harmony uses that manifest to copy
them into the existing app-private directory
`filesDir/rime-shared-1.17.0-ice-da1fbe60-v1`. That exact directory is the intended
actor `asset_dir`. Generated `.olx` files are ignored by Git.

## Attribution and distribution obligations

Copyright and contributor credits remain those in the original Rime Ice sources.
The hook ships their unmodified YAML files as `native-source-*.yaml`, preserving
source headers and credits, including the upstream dictionary contributors
THUOCL, 华宇野风, 现代汉语常用词表 and Tencent word vectors where credited.
The adaptation normalizes spelling whitespace and ü, filters invalid postings,
deduplicates by spelling and text using maximum weight, clamps weights to u32,
sorts postings and serializes OLX1 offsets and records. The runtime `native-olx-sources.json` contains exactly the `base`, `characters`
and `english` entries, each with only `output_sha256`, matching the strict native
loader schema. The separate `native-olx-provenance.json` retains upstream source,
source SHA-256, output SHA-256 and license metadata. Both files are packaged and
listed in `manifest.json`. This notice identifies OpenLess's format conversion.

Distributors must retain copyright, attribution, modification and license notices,
provide the GPL-3.0 license text (packaged as `native-olx-RIME-LICENSE`), and make
complete corresponding source and the conversion/build scripts available under
the applicable GPL terms. The original dictionary sources ship with these packs.
Ensure the distribution's source delivery also includes these checked-in scripts
and locks. Converting to OLX1 does not remove copyleft obligations. Review the
complete combined application's licensing and distribution compliance before
release. This hook does not establish that the application is license-compatible.
Existing TSV attribution and CC BY-SA notices are retained separately. The new
English OLX comes from Rime Ice and carries GPL-3.0 obligations.

## Remaining integration

Rime, preferences and default routing remain unchanged. Native actor startup still
needs to pass the private directory as `asset_dir`. The existing actor loader also
requires legacy `zh.tsv` and `en.tsv`, which this OLX hook does not generate.
Provision those through their established pipeline before enabling that actor.
The platform extraction code skips existing files, so later dictionary revisions
will require an explicit asset-version/migration strategy before rollout.
Public dictionary update selections can point at a different directory and must
not silently replace this actor asset path. No device build or install is required
to test the compiler and packaging contracts.

## Packaging regression tests

Run `PYTHONDONTWRITEBYTECODE=1 python3 openless-all/app/scripts/test-mobile-ime-olx.py`.
The schema regression generates tiny local dictionary fixtures and compiles the
current Rust loader's Serde schema and entry validation in a temporary Cargo
project. It requires Cargo and cached `serde` (with derive) and `serde_json`
dependencies. Cargo runs offline. The test checks acceptance of the generated
runtime manifest and rejection of the separate provenance metadata without
building the application or downloading dictionary sources.
