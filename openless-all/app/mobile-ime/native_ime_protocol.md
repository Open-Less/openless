# Native IME platform protocol proposal

> Status: proposed candidate-decoding protocol. Android and Harmony already use JNI/N-API actor transports for the optional transaction controller, editor snapshot, commit acknowledgement, and undo. Their candidate decoders remain platform-side Rime adapters, and the transports do not yet call `NativeImeEngine::QueryNativeCandidates`. The Core C ABI validator only validates JSON. The proposal below describes the missing native-candidate route.

This proposal defines the target candidate-adapter boundary for routing decoding through `NativeImeEngine`. The Android and Harmony transaction actor path already exists behind a feature gate, though it does not yet provide native Core decoding.


Request fields:

```json
{"version":1,"session":"uuid","raw":"nihao","cursor":5,"touches":[{"position":0,"raw_key":110,"x":0.2,"y":0.4,"layout_id":1,"quality":0.9,"timestamp_ms":1}],"locked_prefix":[],"context":""}
```

Response fields:

```json
{"version":1,"session":"uuid","revision":7,"candidates":[{"text":"你好","start":0,"end":5,"source":"pinyin","score":123}],"composing":"nihao"}
```

Adapters must reject a response when the session, editor generation, resource generation, model generation, or revision is stale. Candidate selection sends the revision and candidate id back to the backend. The Android JNI and Harmony N-API actor transports currently carry transaction commands. Adding candidate decoding requires extending those transports and both live controllers with these fields after API compatibility and source branch alignment are verified. The iOS bridge is outside the current Core transaction scope and must not be described as already supported. Rime remains behind the migration adapter until every supported mobile platform uses the production Core protocol.
