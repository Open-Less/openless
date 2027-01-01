# Edit a vocabulary entry

Clicking a word opens an editor. Cancelling leaves the entry intact.

## Sub-features

- Open a word by its label and dismiss the edit without changing recognition.

## How to get to it (user POV)

Open Vocabulary, outside multiple selection mode. Choose the word or the pencil on its card.

## Driving it with GPUI

Run `node scripts/cicd/lib/acceptance/verify-desktop.mjs gpui`. The fixture adds one word, `OpenLessTestWord`. A click on the term must open the editor with that phrase. Escape must close the dialog. The backend must still return the same ID, phrase and enabled state. Keep the vocabulary line in `gpui.json`.

## Gotchas

An empty or filtered grid cannot prove this journey. The separate pencil action and saving a modified phrase require their own checks.
