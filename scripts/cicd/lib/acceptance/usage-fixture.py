"""Populate only a stopped, disposable smoke profile with known cache receipts."""
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import tempfile
import time
import uuid

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    raise RuntimeError("Usage fixture requires a disposable GitHub-hosted runner")
directory = Path(os.environ["OPENLESS_DATA_DIR"])
assert directory.resolve().parent == Path(tempfile.gettempdir()).resolve()
assert directory.name.startswith("tmp.") and not directory.is_symlink()
path = directory / "openless.sqlite3"
assert path.is_file() and not path.is_symlink()

# The fourth request contributes to reported tokens but has no comparable
# cache metric. Reads are 900 out of 2,000, not the mean of three percentages.
samples = [
    ("inclusive", 1000, 800, None),
    ("excludesCache", 100, 100, 300),
    ("inclusive", 500, 0, 0),
    (None, 1200, None, None),
]
with closing(sqlite3.connect(path.as_uri() + "?mode=rw", uri=True)) as db, db:
    assert db.execute("SELECT COUNT(*) FROM usage_record").fetchone() == (0,)
    for index, (accounting, tokens, read, written) in enumerate(samples):
        row = dict(
            id=str(uuid.uuid4()), occurredAtMs=int(time.time() * 1000) - index,
            kind="llm", purpose="dictationPostprocess", outcome="succeeded",
            provider="fixture", service="fixture", protocol="test", model="synthetic",
            channel="cloud-fixture", inputAccounting=accounting,
            audioMs=None, inputTokens=tokens, outputTokens=75,
            cachedInputTokens=read, cacheWriteInputTokens=written,
            reasoningTokens=None, synthesizedCharacters=None,
        )
        db.execute("""
            INSERT INTO usage_record
                (id, occurred_at_ms, kind, purpose, outcome, provider, service,
                 protocol, channel, model, input_tokens, output_tokens,
                 cached_input_tokens, cache_write_input_tokens, payload)
            VALUES (:id, :occurredAtMs, :kind, :purpose, :outcome, :provider, :service,
                    :protocol, :channel, :model, :inputTokens, :outputTokens,
                    :cachedInputTokens, :cacheWriteInputTokens, :payload)
        """, dict(row, payload=json.dumps(row)))
print("Prepared four synthetic usage records including zero hits and unreported reads")
