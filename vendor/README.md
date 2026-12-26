# Pinned source imports

[The lock](sources.lock.json) records the GitHub repository, upstream revision, published archive checksum, local tree checksum and reviewed file changes for each import. The published crate archive is the byte-level baseline even when its VCS metadata describes an uncommitted release. License and notice files ship with the sources.

| Import | Reason for retaining a local source tree |
| --- | --- |
| GPUI | The [renderer changes](gpui/OPENLESS.md) are required for native windows, overlays and text layout. |
| CPAL | The [audio changes](cpal/OPENLESS_PATCH.md) cover PipeWire behavior and Windows endpoint, COM and buffer lifetimes. |
| Foundry Local SDK | The client pins the deployed WinML ABI. Its build script selects the target platform and reads packages through the workspace ZIP version. |
| Sherpa ONNX Sys | The Android bridge pins its native ABI. Its build script uses the same ZIP reader. |
| DSH Events | The embedded ES module retains the OpenLess event subset and a full license for the temporary plug-in file. The upstream raw-event switch, tool results and reasoning streams are excluded. |
| Rime Stroke | The [pinned dictionary and license](rime-stroke/NOTICE.md) are shared by native Android and HarmonyOS keyboard builds. |

Run `python3 scripts/check-vendor.py` from the repository root to check local snapshots. For an upstream update, download the selected release archive, verify its checksum and revision, and compare the imported files with the existing patch notes. Review every changed file and update the lock with the new upstream and local digests. Run `python3 scripts/check-vendor.py --upstream` to compare the local subset with the release archives, then run the relevant native tests. The check never writes into the source tree.

MicYou has a separate reproducible import that verifies the DSP, inference models, license texts and patch together. See its [upstream guide](../crates/micyou-dsp/UPSTREAM.md).
