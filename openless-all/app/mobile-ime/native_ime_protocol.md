# Native IME platform protocol

All three front ends should call one versioned backend protocol. The platform adapter owns session state and serializes calls per editor. The decoder owns candidates and never calls platform UI code.

Request fields:

```json
{"version":1,"session":"uuid","raw":"nihao","cursor":5,"touches":[{"position":0,"raw_key":110,"x":0.2,"y":0.4,"layout_id":1,"quality":0.9,"timestamp_ms":1}],"locked_prefix":[],"context":""}
```

Response fields:

```json
{"version":1,"session":"uuid","revision":7,"candidates":[{"text":"你好","start":0,"end":5,"source":"pinyin","score":123}],"composing":"nihao"}
```

Adapters must reject a response when the session or revision is stale. Candidate selection sends the revision and candidate id back to the backend. Android JNI, Harmony NAPI, and the iOS bridge should share these exact fields. Rime remains behind the migration adapter until every platform uses this protocol.
