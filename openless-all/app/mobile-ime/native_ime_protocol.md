# Native IME platform protocol proposal

> Status: proposal only. This document is not the current production wire contract. Android and Harmony ordinary input still use the Rime request path, and the current C ABI only validates JSON. The production Core contract is defined by `HostBridge` `Envelope` commands and `ime_transaction` types.

This proposal defines the target adapter boundary after Android and Harmony are migrated. It must not be used to claim that `NativeImeEngine` is already in the platform input path.


Request fields:

```json
{"version":1,"session":"uuid","raw":"nihao","cursor":5,"touches":[{"position":0,"raw_key":110,"x":0.2,"y":0.4,"layout_id":1,"quality":0.9,"timestamp_ms":1}],"locked_prefix":[],"context":""}
```

Response fields:

```json
{"version":1,"session":"uuid","revision":7,"candidates":[{"text":"你好","start":0,"end":5,"source":"pinyin","score":123}],"composing":"nihao"}
```

Adapters must reject a response when the session, editor generation, resource generation, model generation, or revision is stale. Candidate selection sends the revision and candidate id back to the backend. Android JNI and Harmony NAPI should share these fields after migration. The iOS bridge is outside the current Core transaction scope and must not be described as already supported. Rime remains behind the migration adapter until every supported mobile platform uses the production Core protocol.
