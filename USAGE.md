# Use OpenLess

[简体中文](USAGE.zh.md) · [Overview](README.md) · [Online guide](https://openless.top/en/docs/) · [Build from source](docs/development/building.md)

## Install and grant access

Choose a package from [GitHub Releases](https://github.com/Open-Less/openless/releases/latest). Check the [installation guide](https://openless.top/en/docs/installation/) for your system.

### macOS 14 or later

Open the `aarch64.dmg` for Apple silicon or `x64.dmg` for Intel. Drag **OpenLess.app** to **Applications** and launch it there. Development builds may use ad hoc signing. Verify the source before opening one.

For Homebrew, install one channel at a time. Stable and Beta both install **OpenLess.app**.

```sh
brew tap Open-Less/openless https://github.com/Open-Less/openless
brew install --cask openless
```

For Beta, use `openless@beta` in the install command. Avoid `--zap` when switching because it deletes user data. See the [Homebrew guide](docs/guides/homebrew.md) for tap verification, downloads, upgrades, and reminders.

In **System Settings → Privacy & Security**, allow **Microphone** and **Accessibility**. Quit OpenLess completely and reopen it.

### Windows 10 or later

Run the `x64-setup.exe` installer or the `x64_en-US.msi` when available. Use an administrator-managed folder such as Program Files. Launch OpenLess from Start and allow microphone access. Check the shortcut listener in **Settings → Permissions & data**.

On a tablet or 2-in-1, complete [first-time setup](#first-time-setup) before adding [touch controls](#windows-touchscreen-dictation).

### Linux

Install the desktop DEB or RPM with your package manager. Use the same tool for updates. The [headless CLI](docs/linux-cli-and-fallbacks.md) shares the desktop profile.

Allow microphone access. In **Settings → Permissions & data**, check desktop shortcut registration and the input method. If you use Fcitx5, enable its OpenLess addon. For multiline input in Geany with Fcitx5, enable **Accessibility text targets**. Keep the editor focused until insertion finishes.

### iOS 16 or later

1. [Build the app and keyboard extension](docs/development/building.md). Sign the unsigned IPA for your device before installation. Repeat for updates.
2. Open the app and configure recognition. Allow **Microphone** and, if requested, **Speech Recognition**.
3. In **Settings → General → Keyboard → Keyboards → Add New Keyboard**, choose **OpenLess**. Enable **Allow Full Access** only if you want voice control or shared preferences. Basic Chinese and English typing works without it.
4. Hold the globe key in a text field to switch keyboards. System password fields and some apps block third-party keyboards.

See the [iPhone design preview](docs/design/ios-iphone-duo-design.html), [keyboard credits](apps/ios/KEYBOARD.md), and [external materials](apps/ios/MATERIALS.md).

### Android and HarmonyOS

Distribution is on hold. For an in-place upgrade, keep the app ID and signing identity and use a higher `versionCode`. Check [upgrade requirements](docs/development/future-platforms.md) before replacing an installation.

- [Android 8+](platforms/android/README.md) cannot produce a distributable APK from this source yet. For a trusted earlier `com.openless.app` release, choose the APK for your processor, such as `arm64-v8a` or `armeabi-v7a`. Allow installation from that source only as needed. Grant microphone access and enable the OpenLess keyboard for other apps. Accessibility is optional for learning in supported editors.
- [HarmonyOS](platforms/harmony/README.md) packaging requires a verified standalone web bundle. For sideloading, use a signed HAP with a profile for `openless.hm.com` and your device UDID. Install with DevEco Studio or `hdc`. AppGallery requires a signed `.app`. Open the app to configure speech, allow microphone and network access, then enable the input method.

## Dictate on desktop

### First-time setup

1. In **Settings → AI & models**, [configure and test an AI channel](docs/guides/first-time-setup.md). Each channel saves one provider configuration. OpenLess stores service keys in a local credential vault. Tests may incur charges.
2. Review **Settings → Shortcuts**. New profiles use **Fn** on macOS, **right Ctrl** on Windows, and **right Alt** on Linux. Your saved shortcut takes precedence. Windows also supports mouse side buttons and the media play/pause key.
3. Focus a text field. In **Toggle** mode, press once to start and again to stop. In **Push-to-talk** mode, hold the key while speaking and release to finish. Press **Esc** while recording to cancel.
4. Check the result before sending. You can start another dictation while the last one finishes. If insertion fails, look in **History**. If OpenLess reports a clipboard copy, paste with **Cmd+V** or **Ctrl+V**.

### Windows touchscreen dictation

[OpenLess Dock](https://github.com/Open-Less/openless-dock) is an optional toolbar for Windows 10 and 11. Keep OpenLess running. It handles recording, transcription and text insertion.

Tap a blank line in Notepad, tap the microphone on the toolbar, speak, and tap again to stop. Check the text before trying **Backspace** or **Enter**. In a chat app, Enter may send the message.

For push-to-talk, open `···` and choose **Voice Trigger → Hold to Talk**. Hold the microphone to record and release to finish.

### Change the result

- **Style**. Choose **Raw** for minimal edits, **Light polish** for conversation, **Structured** for a task outline, or **Formal** for correspondence. Create a pack or install one from **Marketplace**. If the style changes unexpectedly, check the app rule, then the category rule, then your manual choice.
- **Translation**. In **Tools → Translation**, set your working languages and a different target. During recording, tap **Shift** the configured number of times. Check the target on the capsule. Repeat to turn translation off. If Shift records, choose another translation shortcut.
- **Selected text**. In **Settings → General → Text insertion**, assign a selection shortcut and choose preview. Select text in the original app, press the shortcut, revise the draft, then confirm replacement or cancel. Direct replacement skips preview. A separate answer window can display replies. The current desktop sidebar and shortcut list have no dedicated Ask entry.

### Improve recognition

Add names and acronyms in **Dictionary**. Supported speech providers can receive enabled terms as hints. Polishing prompts can also include them. For recurring errors, open **Tools → Corrections**. Start with a literal replacement. See [number placeholders and regular expressions](docs/guides/correction-rules.md).

In **Settings → Advanced features → Awareness**, review these defaults before dictating sensitive material. All three are on for new desktop profiles.

- **Cursor context** can send nearby text to the polishing model.
- **Learn from corrections** observes edits after insertion in supported fields. Approve a suggestion to save it. Ignored suggestions expire.
- **Expression habits** learns preferences such as line breaks and punctuation.

### Keep dictation local

[Choose a supported local speech engine](docs/guides/first-time-setup.md). Download the model, activate it, and verify the active recognition channel. A local fallback still tries the cloud first. Cloud multimodal models receive audio. Cloud polishing and translation can receive text even with local recognition. Disable those services and sync for local-only dictation.

In **History**, compare saved transcripts and results or replay retained recordings. Review retention in **Settings → Permissions & data**. Clearing history can delete synced text on other devices. Quick notes, activity, and the usage ledger remain separate.

## Dictate from a phone browser

On a trusted local network, open **Settings → General → Phone and remote input** on the computer. Follow the [pairing guide](docs/guides/remote-input.md). Before trusting the root certificate, compare all 64 SHA-256 digits in the phone's certificate details with the computer. Stop if you cannot verify them. Enter the current six-digit code and allow the browser to use the microphone. Enable computer insertion and focus the destination field.

## Sync devices

Sync is optional. The server can see connection metadata and encrypted file sizes.

1. In **Settings → Cloud services**, sign in with GitHub for OpenLess Cloud or test and connect your HTTPS WebDAV server.
2. On the first device, create a vault. The device password is optional. Save the recovery key privately before confirming. It appears only once. Without a trusted device or the key, the service cannot recover your data.
3. On another device, pair with that vault. Compare the full device codes over a trusted channel before approval. For recovery, keep the approval receipt to help detect an outdated copy.
4. Review **What to sync**. OpenLess encrypts the data on your device before upload. The vault includes the dictionary, correction rules, styles, and portable settings. Text history and activity form one optional category. Service credentials, including API keys, are a separate choice. Recordings, models, and login tokens stay out of sync. Disabling a category or revoking access leaves existing copies intact.

## Troubleshoot desktop input

- If the shortcut fails, check **Permissions & data** and conflicts with other apps. On macOS, restart OpenLess after granting Accessibility.
- For empty transcripts, check the microphone and [test the active channel](docs/guides/first-time-setup.md).
- In [Windows fullscreen games](https://github.com/Open-Less/openless/issues/457), try borderless windowed mode. Run the game and OpenLess at the same privilege level. Open the chat field before dictating.
