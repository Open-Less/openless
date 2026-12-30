# Component Gallery

Inspect built-in controls without leaving the current workspace.

## Sub-features

- Open with the shortcut, browse four tabs and dismiss the sheet.

## How to get to it (user POV)

Press Cmd+Shift+G on macOS or Ctrl+Shift+G elsewhere. Settings → Advanced → Diagnostics also offers Component Gallery → Open.

## Driving it with GPUI

With an available desktop display, run `node scripts/cicd/lib/acceptance/verify-desktop.mjs gpui`. At 760 × 520 the shortcut must open the sheet, each tab must render, clicking Tokens must keep the sheet open and Escape must close it. Keep the component gallery line in `gpui.json`.

## Gotchas

The harness switches to the other tabs to prepare the click on Tokens. Verify their hit targets and the Diagnostics entry separately if they changed.
