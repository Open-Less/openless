# Cancel while idle

Cancellation should return immediately when no recording session exists.

## Sub-features

- The full cancellation command and its short alias.

## How to get to it (user POV)

A launcher can invoke `openless --cancel-dictation` or `openless --cancel`.

## Driving it with the desktop CLI

Run `node scripts/cicd/lib/acceptance/verify-desktop.mjs cancel` on macOS or Windows. Each invocation must exit 0 and create its own lock in a fresh home. On macOS the private socket must disappear after each process exits. Keep both JSON files and `identity.txt`.

## Gotchas

An installed app may have a live recording. Use only the isolated helper. This journey covers the idle branch, independent of in-flight cancellation and Linux's separate CLI.
