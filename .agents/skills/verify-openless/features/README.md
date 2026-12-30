# OpenLess desktop verification map

Use [the helper](../SKILL.md) from the repository root. Each GPUI command runs all three UI journeys in a single fresh session. Keep one transcript for that run. The test supplies a disposable backend and synthetic device adapters without provider credentials, recording or system shortcuts.

| Journey | Observable result |
| --- | --- |
| [Gallery](gallery.md) | The keyboard opens the sheet and Escape dismisses it. |
| [Vocabulary](vocabulary.md) | A pointer click opens the selected word. Cancelling preserves the stored entry. |
| [Style packs](styles.md) | Wheel input reaches the last tile at three window sizes. |
| [Idle cancellation](cancel.md) | Both command-line spellings exit without leaving an active instance. |

Record each entry point separately. Fixture navigation establishes starting state. A direct page setup cannot prove sidebar navigation. When the fixture lacks a precondition, keep the failing transcript and describe the gap.
