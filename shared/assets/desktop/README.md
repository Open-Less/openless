# Desktop visual assets

The OpenLess artwork, guide media, and catalogs in this directory are byte-for-byte copies of the original assets from the local `refactor/l0-clean-slate` reference and its parent `8bc4fc47`. The original files are in `shared/assets/desktop` and `crates/desktop-ui/assets` in those revisions.

- `icon.png` is the 512-pixel application artwork. `128x128@2x.png` is the 256-pixel logo used inside the UI. `tray-template.png` is the original 72-pixel template artwork.
- `guide/desktop-guide.json` is the original tutorial page catalog. It references the original `shortcut`, `advanced`, and `materials` H.264 clips. Each clip contains a single video track.
- `app-catalog.json`, `settings.json`, and `styles.json` preserve app categories and identifiers, settings search targets, and built-in style metadata. `languages.json` provides localized display names for the existing [language identifiers](../../contract/language-catalog.json).
- Platform packaging owns the original [macOS ICNS](../../../apps/desktop/packaging/macos/OpenLess.icns), [Windows ICO](../../../apps/desktop/packaging/windows/OpenLess.ico), and [Linux PNG sizes](../../../apps/desktop/packaging/linux/icons/hicolor).

The eight [locale files](../../locales) preserve the original shared translations. The desktop uses three original copy overrides and one title alias from [desktop-overrides.json](../../locales/desktop-overrides.json), which also records the retired title. [usage.json](../../locales/usage.json) preserves the original ledger matrix in the same locale column order. Its keys resolve under `ledger.*`.

## Original component credits

Rare UI by Swami Malode provided the visual references for the Overview annual activity calendar and expandable ranking, password fields, toast panel, and Ask prompt and streaming response. Copyright © 2026 Swami Malode. The original terms are retained in the [Rare UI license](../../licenses/rare-ui-LICENSE.txt). The original app links to these components from Settings → About and updates → Component credits. [Rare UI](https://rareui.com)

## Kit and media notices

- The [kit artwork](../../../crates/adapters/desktop-ui-kit/assets) includes the original [Lucide icons](../../../crates/adapters/desktop-ui-kit/assets/LICENSE-Lucide), [Kubai duotone icons](https://icons.kubai.design/), and the embedded component glyphs from OpenLess. The About page retains the original component credits.
- The guide reads the local video tracks with [mp4](../../../crates/adapters/desktop-ui-kit/assets/LICENSE-mp4) and decodes them with the [OpenH264 Rust bindings](../../../crates/adapters/desktop-ui-kit/assets/LICENSE-OpenH264-Rust) and the [Cisco OpenH264 library](../../../crates/adapters/desktop-ui-kit/assets/LICENSE-OpenH264). The author of the [Rust bindings](https://github.com/ralfbiedert/openh264-rs/tree/7cf11db3aae7b38309d9beb2ddaca3d3483fc1d9) identifies the wrapper as BSD-2-Clause. The build uses the source feature. Keep the notices with distributed materials and check [Cisco's guidance](https://www.openh264.org/faq.html) for the chosen distribution method.
- The [local speech check](../local-asr-test.wav) is the original OpenLess test utterance from `refactor/l0-clean-slate`, blob `4f213a3dc64600eb82b99d60421b03134663e69c`. It is the only audio sent to the installed model when Test is selected. The model check uses neither a microphone nor a remote transcription provider.

## Runtime asset sources

- `builtin-styles.json` preserves the five original built-in style documents with their IDs, authors, examples and versions from `crates/core/src/builtin_styles/catalog.json` at `8bc4fc47`. The existing `styles.json` contains their localized presentation metadata.
- `guide/{shortcut,advanced,materials}.wav.gz` preserves the original separate narration from `crates/desktop-ui/assets/guide` at `8bc4fc47`. The macOS bundle and Linux staging tree unpack the tracks as WAV and use the existing embedded silent videos.
- The original [dictation prompts](../../prompts), [sync disclosure](../../sync-disclosure.json), [public updater trust anchor](../../updater.pub), [vocabulary presets](../vocab-presets.json), and [remote input client](../remote-input) come from `8bc4fc47`. [Version metadata](../../version.json) carries the original public version and revision and is used by native packaging.
- The [OpenLess license](../../licenses/OpenLess-LICENSE.txt) accompanies the original assets. The packages also carry the preserved notices for [Sherpa-ONNX](../../licenses/sherpa-onnx-LICENSE.txt), [ONNX Runtime](../../licenses/onnxruntime-LICENSE.txt), CPAL, and the kit resources when staged as a macOS bundle or Linux tree.
