<p align="center">
  <img src="shared/assets/desktop/128x128@2x.png" alt="OpenLess" width="128" height="128" />
</p>

<h1 align="center">OpenLess</h1>

<p align="center">Open-source voice input. Dictate a message or turn a spoken feature request into a detailed prompt at your cursor.</p>

<p align="center">
  <a href="https://openless.top"><strong>Website</strong></a>
  &nbsp;·&nbsp;
  <a href="https://openless.top/en/docs/"><strong>Online Docs</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Open-Less/openless/releases/latest"><strong>Download</strong></a>
  &nbsp;·&nbsp;
  <a href="docs/architecture/blueprint.md"><strong>Architecture</strong></a>
  &nbsp;·&nbsp;
  <a href="tools/check-architecture.py"><strong>Architecture checks</strong></a>
  &nbsp;·&nbsp;
  <a href="README.md">English</a>
  &nbsp;/&nbsp;
  <a href="README.zh.md">中文</a>
</p>

<p align="center">
  <a href="https://github.com/Open-Less/openless/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Open-Less/openless?style=flat-square&color=2c5282" /></a>
  <a href="https://github.com/Open-Less/openless/releases" title="GitHub Releases assets only"><img alt="GitHub Releases Downloads" src="https://img.shields.io/github/downloads/Open-Less/openless/total?label=GitHub%20Release%20downloads&style=flat-square&color=c05621" /></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/Open-Less/openless?style=flat-square&color=2f855a" /></a>
  <a href="https://github.com/Open-Less/openless"><img alt="Stars" src="https://img.shields.io/github/stars/Open-Less/openless?style=flat-square&color=805ad5" /></a>
</p>

## Start dictating

1. Download the desktop release from [GitHub Releases](https://github.com/Open-Less/openless/releases/latest) and follow the [installation and permissions guide](https://openless.top/en/docs/installation/).
2. Choose a local speech engine or cloud provider in [first-time setup](https://openless.top/en/docs/setup/). OpenLess is free; third-party cloud providers may charge for API usage.
3. Try a sentence in a blank document. Press the shortcut once to start and again to stop, or hold and release in push-to-talk mode. Check the text at your cursor — you can start another dictation while the first one finishes.

Desktop targets macOS 14+, Windows 10+, and Linux, built on a single shared Rust core designed to power future iOS, Android, and HarmonyOS thin shells without duplicating business logic.

## Turn a spoken request into a prompt

Suppose you want to rearrange six videos on the homepage. Halfway through, you remember that two videos only load after a click. At the end, you add that the new order must stay fixed.

Choose **Built for Builders** to organize the request into goals, problems, expected behavior, and constraints. Check the order and constraints against the transcript before you send the prompt.

![Transcript in History](https://openless.top/assets/docs/media/structured-prompt-before.png)
![Prompt organized by goals, problems, expected behavior, and constraints](https://openless.top/assets/docs/media/structured-prompt-after.png)

See the [dictation demos](https://openless.top/en/docs/voice-input/) for more examples.

## Everyday use and privacy

- **Styles & auto-routing**: Assign different styles to chat apps, terminals, and code editors. Create custom style packs or install packs from the community marketplace.
- **Dictionary, corrections & translation**: Add names and domain terms to your personal dictionary, fix recurring errors with correction rules, translate dictation on the fly, or preview and apply voice edits to selected text.
- **Remote phone input**: Dictate from a phone browser on the same local network over TLS/WebSocket. Verify the full certificate fingerprint before trusting it.
- **Privacy & optional E2EE sync**: Cloud speech providers receive audio; cloud polishing can send transcripts, dictionary terms, and nearby text when cursor context is enabled. Optional cloud sync encrypts snapshots locally (Epsilon+ post-quantum hybrid E2EE) before upload. Before dictating sensitive material, review your channels, learning, history, and sync settings in the [online docs](https://openless.top/en/docs/).

## Architecture & local development

OpenLess is organized as a strict three-layer Rust workspace (`SCC = 0`, dependency inversion enforced by [tools/check-architecture.py](tools/check-architecture.py)):

```text
crates/
  domain/*         # Pure domain models, state machines, and abstract ports (zero UI/DB/HTTP/OS deps)
  application/     # Use-case composition and the single CoreFacade
  adapters/*       # Storage & migration, keychain, providers/local ASR, E2EE sync, marketplace,
                   # desktop-ui-kit (sole GPUI/IME wrapper), desktop-views, desktop-services,
                   # and per-OS adapters (os-macos / os-windows / os-linux)
apps/
  desktop/         # Desktop entrypoint & per-platform packaging manifests
shared/            # Cross-platform static assets (locales, icons, prompts, licenses, metadata)
```

Verify architecture boundaries and run the test suite locally:

```bash
cargo metadata --format-version 1 --no-deps | python3 tools/check-architecture.py
cargo test --workspace --jobs 4
```

See [docs/architecture/blueprint.md](docs/architecture/blueprint.md), [docs/architecture/base-reuse-audit.md](docs/architecture/base-reuse-audit.md), and [AGENTS.md](AGENTS.md) for engineering rules and workspace layout.

## Join the project

[Workspace](Cargo.toml) · [Architecture Blueprint](docs/architecture/blueprint.md) · [Engineering Rules](AGENTS.md) · [Cross-session style memory discussion](https://github.com/Open-Less/openless/issues/46)

QQ Group 1: `1078960553` · QQ Group 2: `1095794054`

## Sponsors

<p align="center">
  <a href="https://www.mivra.dev/" target="_blank" rel="noopener">
    <img alt="Mivra" src="https://www.mivra.dev/web/mivra/assets/logo/site/header-logo.png" height="52" />
  </a>
  <br/>
  <a href="https://www.mivra.dev/" target="_blank" rel="noopener">Mivra (mivra.dev)</a>
</p>

Mivra offers cloud and bare-metal servers in Hong Kong and the United States, gaming cloud services, and custom configurations.

## Developers and contributors

<table align="center">
  <tr>
    <td align="center" width="170">
      <img src="assets/people/tripmc.png" width="80" height="80" alt="TRIP" /><br/>
      <strong><a href="https://tripcode.top/" target="_blank" rel="noopener">TRIP</a></strong><br/>
      <sub>Author</sub>
    </td>
    <td align="center" width="170">
      <img src="assets/people/Chris233.png" width="80" height="80" alt="Chris233" /><br/>
      <strong><a href="https://github.com/H-Chris233" target="_blank" rel="noopener">Chris233</a></strong><br/>
      <sub>Author / Maintainer</sub>
    </td>
    <td align="center" width="170">
      <img src="https://image.bigsong.site/file/1787214963742_b40cd86b033a60bcc8562f7f053c4900.jpg" width="80" height="80" alt="bigsong" /><br/>
      <strong>bigsong</strong><br/>
      <sub>Contributor / QA</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="170">
      <img src="https://github.com/HKLHaoBin.png" width="80" height="80" alt="HKLHaoBin" /><br/>
      <strong><a href="https://github.com/HKLHaoBin" target="_blank" rel="noopener">HKLHaoBin</a></strong><br/>
      <sub>Android Author / Maintainer</sub>
    </td>
    <td align="center" width="170">
      <img src="assets/people/cooper.png" width="80" height="80" alt="Cooper" /><br/>
      <strong><a href="https://github.com/Cooper-X-Oak" target="_blank" rel="noopener">Cooper</a></strong><br/>
      <sub>Contributor</sub>
    </td>
    <td align="center" width="170">
      <img src="https://github.com/aeoform.png" width="80" height="80" alt="aeoform" /><br/>
      <strong><a href="https://github.com/aeoform" target="_blank" rel="noopener">aeoform</a></strong><br/>
      <sub>Contributor / Linux Maintainer</sub>
    </td>
  </tr>
</table>

## Credits and license

Thanks to our sponsors, contributors, and the LinuxDo community for feedback and testing.

The activity card, password eye animation, notifications, and Ask Anything prompt box adapt Rare UI components. Copyright (c) 2026 Swami Malode. [MIT + Commons Clause + Attribution](shared/licenses/rare-ui-LICENSE.txt). Additional third-party license notices are bundled under `shared/licenses/` and viewable in **Settings → About & updates**.

OpenLess 2.0 is licensed under [AGPL-3.0-only](LICENSE). Published 1.x releases retain their original MIT license.
