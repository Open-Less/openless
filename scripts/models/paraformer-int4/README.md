# Paraformer zh/en INT4 b64 bundle

This is a locally built derivative, not a claimed public download release. The
standard ModelCatalog registers it in the same Sherpa ModelStore as the 31 MB
`zipformer-zh-14m-streaming` Chinese streaming option. Network installation returns
an actionable unsupported error; no placeholder remote weight URL is used.

## Reproduce (weights never belong in git)

Use Python 3.13 and an isolated environment outside the checkout:

```sh
: "${OPENLESS_SCRATCH:?Set an external working directory}"
: "${OPENLESS_MODEL_DIR:?Set the parent directory of the pa model inputs}"
python3.13 -m venv "${OPENLESS_SCRATCH}/paraformer-build-venv"
"${OPENLESS_SCRATCH}/paraformer-build-venv"/bin/pip install -r scripts/models/paraformer-int4/requirements.txt
PYTHON="${OPENLESS_SCRATCH}/paraformer-build-venv"/bin/python \
  bash scripts/models/paraformer-int4/build.sh \
  "${OPENLESS_MODEL_DIR}/pa" \
  "${OPENLESS_SCRATCH}/paraformer-bundle"
```

Input is the **hash-pinned compact INT8** `model.compact.onnx` (73,837,614
bytes), not arbitrary FP32 weights, plus the original tokens. The script checks
both inputs, reconstructs INT8 MatMul weights as float, then uses symmetric
MatMulNBits with block size 64 / accuracy level 4. It produces 224 MatMulNBits
nodes and retains metadata. This does not recover information lost in INT8
rounding and does not imply that every tensor is INT4. Dependencies are pinned
and the final SHA-256 check fails closed if serialization differs.

Package the two output files as application resources; at packaging/startup call:

```rust,ignore
store.seed_bundled_model("paraformer-zh-en-small-int4-b64", bundle_directory)?;
```

ModelStore validates size/hash before atomic installation into
`<models_root>/sherpa-onnx/paraformer-zh-en-small-int4-b64/`, supports idempotent
seeding, and rejects corrupt bundles. No production application resource is added
by this change. Both Android and Windows runtime loaders select the INT4 filename.

## Evidence and limitations

Source: `${OPENLESS_MODEL_DIR}/COMPRESSION-REPORT.md`.
Model: **43,161,497 bytes** (43.16 decimal MB); tokens: 75,352 bytes.
Previously verified native sherpa-onnx 1.13.8 reading; one-thread RTF 0.03204,
clean Chinese CER 4.2278%, +10 dB noise CER 5.6083%, mixed English 20/42 (47.62%).
These are the report's measurements, not a new benchmark or a lossless claim:
compact INT8 had better accuracy (3.2787%, 4.9180%, 57.14%).

The zero-weight `OfflineSpeechCleaner` runs only on final local transcripts
(including local fallbacks), before final publication/polish. Isolated fillers
are removed; ambiguous normal words and two-character reduplications stay intact.
User correction rules supply terminology casing (no guessed dictionary entries).
PunctuationRestorer is an optional local adapter contract, not an installed model.
Missing/unavailable or lexically-changing output falls back to deterministic
punctuation. Latency smoke tests report average short-utterance time; arbitrary
transcript lengths/hosts cannot have a universal <0.1 ms guarantee.
