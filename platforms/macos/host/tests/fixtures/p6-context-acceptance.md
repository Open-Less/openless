# Controlled editor on macOS

Grant Accessibility to the test build. Use a disposable plain text editor with exactly `P6_BEFORE P6_SELECTED P6_AFTER`. Select only `P6_SELECTED`. Never use private text.

Build from the repository root with `cargo test --locked -p openless-desktop --bin openless --no-run`. Start the following command and return focus to the fixture during the delay.

```sh
sleep 5 && OPENLESS_P6_CONTROLLED_EDITOR=1 cargo test --locked -p openless-desktop --bin openless real_host_document_capture_uses_the_frozen_original_range_and_live_opt_in -- --ignored
```

In the integrated app, repeat with cursor context disabled, Accessibility denied, a protected field, a focus change and cancellation. Check for absent document data and continued ordinary dictation. Try a long Han selection with whitespace and a unique middle token. Check history, output and the location label in Raw, translation and styled modes.

Dictate `请使用 Codox 完成这个任务`. Correct just the name, then try replacing the sentence and editing a different occurrence. Check that ambiguous edits yield no learning. Compare with [the controlled range cases](../../../../../crates/core/src/api/corrections/range_identity.rs). Add `Codex` manually. Check the next request and actual recognition separately.

Record build, editor version, permissions, learning settings and results for the synthetic text. Do not log the surrounding field.
