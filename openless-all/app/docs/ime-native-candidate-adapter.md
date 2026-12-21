# Native candidate adapter

Android and Harmony callers can use the existing actor create and dispatch exports with native-only resources. This Core adapter generates candidates. It does not grant editor access or perform editor writes.

## Startup

Pass `native_asset_dir` in the existing create JSON alongside decimal-string `dataset` and `replica`. The live actor also retains its existing `replica` value `auto` support.

```json
{"dataset":"1","replica":"2","native_asset_dir":"/private/ime/native"}
```

The directory must contain `base.olx`, `characters.olx`, `english.olx`, and `native-olx-sources.json`. The existing loader checks all expected SHA-256 digests and pack kinds before publishing the complete decoder resource generation. The manifest must come from the trusted build/install pipeline. A manifest stored beside mutable packs does not authenticate its own provenance.

`asset_dir` remains the existing legacy TSV resource option. Native-only callers omit it. `native_asset_dir` does not require or load `zh.tsv` or `en.tsv`. If both directories are supplied, legacy loading retains its existing validation and startup failure behavior. The explicitly supplied native directory then takes precedence for native resources. Missing or invalid explicit native resources leave the actor available, with native queries returning `native_unavailable`.

## Candidate generation

Use the existing version 1 dispatch envelope and monotonically increasing decimal-string request IDs. Enter the editor with its real field privacy and target certainty, then refresh composition through the existing context protocol. Do not claim a verified target without platform evidence. Obtain scope and candidate revision from the returned state and dispatch the following command.

```json
{
  "version": 1,
  "request": "3",
  "command": {
    "command": "query_native_candidates",
    "scope": {"session":"42","generation":"1","revision":"1"},
    "revision":"1"
  }
}
```

The example IDs are illustrative. Callers must use the actor's current returned values. The outer export response preserves the bridge response as an opaque JSON string in `response`. Read candidates and their current revision from the returned state. Candidate generation works with an uncertain target and without a live editor write grant. It retains field privacy, scope, revision, and transaction-phase checks.

Unsupported native configuration, including T9, double pinyin, and overlength composition, returns `native_unsupported`. Unavailable resources or decoding failure return `native_unavailable`. Stale scope or revision remains explicit. Callers must surface these results and must never invoke Rime automatically after a native error.

Candidate selection and editing continue through the existing transaction, platform evidence, write claim, readback, and acknowledgment paths. This adapter adds no editor evidence and changes none of those barriers.

## Remaining platform work

The Android/Harmony startup owner must install the verified OLX assets and trusted manifest, pass the private directory through the existing create export, dispatch candidate queries from the current input session, and consume returned candidate state. Device integration must verify lifecycle, privacy transitions, stale response rejection, and candidate selection through the existing editor acknowledgment protocol. Platform build, packaging, device execution, and renderer changes are outside this Core-only change.
