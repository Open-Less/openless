---
name: verify-openless
description: Exercise OpenLess desktop keyboard, vocabulary, style grid and idle cancellation behavior with an isolated GPUI harness or a freshly built app. Use for desktop regressions and acceptance evidence.
---

# Verify OpenLess desktop

Work from the repository root. Read the [feature map](features/README.md) and the matching journey. The [build guide](../../../docs/development/building.md) covers native prerequisites.

## Launch

These are short-lived commands. Each drive builds its target with the locked dependency graph, runs it with a fresh home, and exits. The GPUI run starts a real local backend and hidden windows. A journey becomes usable when its widget renders and accepts input. The idle CLI must acquire its own instance lock without opening a window.

## Doctor

Run `node scripts/cicd/lib/acceptance/verify-desktop.mjs doctor`. It reads offline Cargo metadata. Require both the UI test and the desktop binary from this checkout. A successful doctor alone proves no user action.

## Drive

```sh
node scripts/cicd/lib/acceptance/verify-desktop.mjs gpui
node scripts/cicd/lib/acceptance/verify-desktop.mjs cancel
```

On Linux, run the GPUI command under a private X11 session after installing the [display dependencies](../../../.github/actions/smoke-desktop/action.yml), including Noto CJK fonts.

```sh
dbus-run-session -- xvfb-run -a -s "-screen 0 1440x990x24" node scripts/cicd/lib/acceptance/verify-desktop.mjs gpui
```

Run the cancel command on macOS or Windows. It embeds a fresh bundle identifier and data directory. Run one build at a time per target directory. Keep the default `target/verify-openless` or set `OPENLESS_VERIFY_TARGET_DIR` to a dedicated directory named `verify-openless`. Do not substitute an installed binary.

## Evidence

Pass an existing directory as the last argument to retain proof there. Otherwise the helper prints a private directory under the system temp folder. Keep the command, status, action and resulting state in its JSON transcript. Require exit 0 and `passed.txt`. For a visual change also capture before and after frames in an isolated session. These headless checks cover event handling and measured geometry. Record hardware, real authorization and other entry points separately.

## Cleanup

The helper stops the child it started on timeout and removes its disposable home on exit, including on failure. Build products and evidence stay separate. If interrupted, inspect only this run's paths. Leave the user's app, desktop session and settings alone.
