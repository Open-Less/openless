# Correction Rules Guide

Correction rules apply deterministic replacements after speech recognition or selection edits. Enabled rules run sequentially in list order. Disabled or invalid rules are skipped without blocking dictation.

## Matching Modes

### 1. Literal Replacement (Default)

When **Regex** mode is off (`isRegex` is `false` or omitted) and the pattern does not contain `{num}`, rules match literally. Text such as `c++`, `foo.bar`, `(test)`, `/plan`, or `regex:(a)` is never parsed as a regular expression.

| Pattern | Replacement | Example |
| --- | --- | --- |
| `几粒` | `几例` | `这里有几粒样品` → `这里有几例样品` |
| `c++` | `C++` | `use c++` → `use C++` |

### 2. Number Wildcard (`{num}`)

With **Regex** mode off, a pattern may contain **one** `{num}` token (with non-empty prefix or suffix) to match consecutive Arabic digits or common Chinese numerals (`零〇一二两兩三四五六七八九十百千万萬亿億几幾`).

| Pattern | Replacement | Example |
| --- | --- | --- |
| `{num}粒` | `{num}例` | `2粒 and 两粒` → `2例 and 两例` |

Literal rules cannot include `{num}` in the replacement text.

### 3. Regular Expressions (Optional `isRegex`)

On desktop, turn on **Regex** when editing a correction rule. On iPhone, open the vocabulary menu, choose **Correction Rules** and enable **Regular Expression** in the rule editor. Existing rules use literal or numeric matching until you opt in. Leave the replacement empty to remove matched text.

The [rule engine](../../crates/domain/src/correction/engine.rs) uses Rust `regex` and supports inline flags such as `(?i)` (case-insensitive) and `(?m)` (multiline). Backreferences (e.g. `\1`) and look-around assertions (e.g. `(?=...)`, `(?!...)`) are **not** supported.

A replacement can insert the matched text or a capture group.

- `$0` inserts the entire match
- `$1`, `$2`, or `${1}` inserts a numbered capture group
- `$name` or `${name}` inserts a named capture group (e.g. `(?<val>\d+)`)
- `$$` inserts a literal `$`
- Use braces whenever a capture reference is followed by ASCII letters, digits, or underscores (`${1}a`, not `$1a`)
- `{num}` is not expanded in regex mode; use `\d+` instead

| Pattern | Replacement | Example |
| --- | --- | --- |
| `(\d+)\s*粒` | `$1例` | `12 粒样品` → `12例样品` |
| `(?i)(?-u:\b)open\s+less(?-u:\b)` | `OpenLess` | `和open LESS记录` → `和OpenLess记录` |
| `(?<val>\d+)\s*USD` | `$$${val} USD` | `50 USD` → `$50 USD` |

In the currency example, `$$` prints a dollar sign and `${val}` inserts the captured digits. Rust `regex` treats CJK characters as `\w` by default. For mixed CJK/ASCII text, use `(?-u:\b)` for ASCII word boundaries.

Outer whitespace on patterns and replacements is trimmed when saved. Use `\s` or `[ ]` when a regex needs leading or trailing spaces.

## Validation and Resource Limits

Regex rules and their replacement references are validated when saved:

- Empty or whitespace-only patterns
- Invalid syntax or unsupported backreferences / look-around
- Length and complexity limits (512-byte pattern, 16 KiB replacement, 256 KiB compiled automaton and DFA cache each, nesting depth 64)
- Unclosed `${...}` or empty `${}` references
- Out-of-range numbered capture references (e.g. `$2` with only one capture group)
- Unknown named capture groups (including a `${1}a` hint when `$1a` is written)

OpenLess caches up to 128 compiled expressions and evicts the least recently used entry first. Each rule can produce up to the larger of four times its input size or its input size plus 64 KiB, with an upper limit of 4 MiB of additional text. If a rule exceeds this limit, OpenLess skips that rule and keeps the changes made by earlier rules.

## Compatibility and Cross-Platform Notes

- Existing SQLite payloads without `isRegex` decode as `false`. The value `is_regex == false` is omitted during serialization, preserving legacy literal, `{num}`, and learned rules.
- `edit_plan` calls `apply_rule`, which handles literal and `{num}` patterns only and never executes regexes.
- Dictation and selection use the shared Core for all three rule types. The [sync validator](../../crates/core/src/local_documents/validate.rs) checks regex patterns and replacement references. The iOS app sends eligible literal rules to the keyboard. During cold starts the keyboard skips regex and `{num}` patterns so it cannot mistake them for literal text.
