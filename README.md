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
  <a href="USAGE.md"><strong>User guide</strong></a>
  &nbsp;·&nbsp;
  <a href="scripts/cicd/lib/arch.mjs"><strong>Architecture checks</strong></a>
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

1. Download the macOS, Windows, or Linux package from [GitHub Releases](https://github.com/Open-Less/openless/releases/latest). Follow the [installation and permissions guide](USAGE.md). On macOS, you can also use [Homebrew](docs/guides/homebrew.md).
2. Choose a local engine or cloud provider in [first-time setup](docs/guides/first-time-setup.md). OpenLess is free. Providers may charge for use.
3. Try a sentence in a blank document. Press the shortcut once to start and again to stop, or hold and release it in push-to-talk mode. Check the text at the cursor. You can start another dictation while the first one finishes.

Using a Windows tablet? [OpenLess Dock adds touch controls for dictation, Backspace and Enter](USAGE.md#windows-touchscreen-dictation).

The iOS 16+ app and keyboard extension require signing before installation. Android and HarmonyOS distribution is on hold. See [platform instructions](USAGE.md) and [mobile upgrade requirements](docs/development/future-platforms.md).

## Turn a spoken request into a prompt

Suppose you want to rearrange six videos on the homepage. Halfway through, you remember that two videos only load after a click. At the end, you add that the new order must stay fixed.

Choose **Built for Builders** to organize the request into goals, problems, expected behavior, and constraints. Check the order and constraints against the transcript before you send the prompt.

![Transcript in History](https://openless.top/assets/docs/media/structured-prompt-before.png)
![Prompt organized by goals, problems, expected behavior, and constraints](https://openless.top/assets/docs/media/structured-prompt-after.png)

See the [dictation demos](https://openless.top/en/docs/voice-input/) and [polishing examples](docs/references/polish-reference-examples.sample.jsonl).

## Everyday use and privacy

- Assign different styles to your chat app and code editor. Create a style pack or install one from the marketplace.
- Add names and terms to your dictionary. Use [correction rules](docs/guides/correction-rules.md) for recurring errors. You can also translate dictation or preview edits to selected text.
- [Dictate from a phone browser](docs/guides/remote-input.md) on the same local network. Verify the full certificate fingerprint before trusting it.
- Cloud speech providers receive audio. Cloud polishing can send transcripts, dictionary terms, and nearby text. Desktop cursor context is on by default. Before dictating sensitive material, [review your channels, learning, history, and optional encrypted sync](USAGE.md).

## Join the project

[Repository docs](docs/index.md) · [Build guide](docs/development/building.md) · [Workspace](Cargo.toml) · [Contributing](CONTRIBUTING.md) · [Cross-session style memory discussion](https://github.com/Open-Less/openless/issues/46)

QQ group 1 1078960553 · QQ group 2 1095794054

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

The activity card, password eye animation, notifications, and Ask Anything prompt box adapt Rare UI components. Copyright (c) 2026 Swami Malode. [MIT + Commons Clause + Attribution](shared/licenses/rare-ui-LICENSE.txt). See [all component credits](docs/ATTRIBUTION.md) or **Settings → About & updates → Component credits**.

OpenLess 2.0 uses [AGPL-3.0-only](LICENSE). Published 1.x releases retain their original MIT license.
