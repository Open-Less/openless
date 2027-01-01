"""Verify the installed DMG on fresh and synthetic Beta.2 profiles on a disposable Mac."""
from base64 import b64decode
from contextlib import closing, contextmanager
from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import time
from uuid import uuid4
import wave


ENDPOINT = Path("/tmp/com_openless_app_si.sock")
SESSION = "bae4f876-c76e-4ce3-9aed-fb105f81ca05"
MIGRATIONS = Path(__file__).resolve().parents[4] / "crates/core/src/store/migrations"


def seed(database):
    # Compare against the migration files in the released Beta.2 source at 2179aa270.
    scripts = [
        ("0001_init.sql", "965c3a065c5098a912d2f877d6b7770d2c20202a"),
        ("0002_source.sql", "8ef7166147ee1d915fa4877a93748f5161b44861"),
    ]
    now = datetime.now(timezone.utc)
    stamp = int(now.timestamp() * 1000)
    prefs = {"audioCueOnRecord": False, "futureFlag": {"nested": [1, 2, 3]}}
    entry = dict(id=SESSION, createdAt=now.isoformat(), source="voice",
                 rawTranscript="升级校验", finalText="升级校验 🎙️", mode="light",
                 insertStatus="inserted", hasAudioRecording=True, durationMs=1000)
    word = dict(id="beta-word", phrase="OpenLess", enabled=True, hits=7,
                note="保留词典", createdAt=now.isoformat())
    recording = database.parent / "recordings" / f"{SESSION}.wav"
    recording.parent.mkdir(parents=True)
    with wave.open(str(recording), "wb") as audio:
        audio.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
        audio.writeframes(bytes(32000))
    with closing(sqlite3.connect(database)) as db, db:
        for version, (file, blob) in enumerate(scripts, 1):
            path = MIGRATIONS / file
            assert subprocess.check_output(["git", "hash-object", path], text=True).strip() == blob
            db.executescript(path.read_text())
            db.execute("INSERT INTO schema_migration VALUES(?, ?, ?)", (version, stamp, "2.0.5-Beta.2"))
        db.execute("PRAGMA user_version = 2")
        db.execute("INSERT INTO store_document VALUES('preferences.json', ?, 1, ?)",
                   (json.dumps(prefs), stamp))
        db.execute("INSERT INTO history_session VALUES(?, 0, ?, ?, 'voice', NULL, 1, 1000, ?)",
                   (SESSION, entry["createdAt"], stamp, json.dumps(entry)))
        db.execute("INSERT INTO dictionary_entry VALUES(?, 0, ?, ?, 1, 7, ?, ?, ?)",
                   (word["id"], word["phrase"], word["phrase"].lower(), word["note"],
                    word["createdAt"], json.dumps(word)))
    return prefs, entry, word, recording, recording.read_bytes()


def verify_preserved(db, fixture):
    prefs, entry, word, recording, original = fixture
    for expected, query in [
        (prefs, "SELECT payload FROM store_document WHERE name='preferences.json'"),
        (entry, "SELECT payload FROM history_session WHERE id=?"),
        (word, "SELECT payload FROM dictionary_entry WHERE id=?"),
    ]:
        stored = json.loads(db.execute(query, (expected["id"],) if "id" in expected else ()).fetchone()[0])
        for key, value in expected.items():
            assert stored[key] == value, f"upgrade changed {key}"
    assert recording.read_bytes() == original, "recording changed during upgrade"


def reference_manifest(folder, sequence):
    path = folder / ".openless-copy.json"
    assert folder.resolve(strict=True) == folder, f"redirected reference directory: {folder}"
    assert path.is_file() and not path.is_symlink() and path.stat().st_nlink == 1
    manifest = json.loads(path.read_bytes())
    assert manifest["owner"] == "openless.dictation-references.v1"
    assert type(manifest["created_ms"]) is int and manifest["created_ms"] > 0
    assert type(manifest["next_sequence"]) is int and manifest["next_sequence"] == sequence, folder
    assert manifest["temporary"] == {}, folder
    return manifest


def seed_references(copies, attachments):
    # Require the installed app to have initialized both stores before staging any files.
    cache = reference_manifest(copies, 1)
    durable = reference_manifest(attachments, 1)
    text = copies / f".copy1-{uuid4().hex}.txt"
    image = copies / f".copy2-{uuid4().hex}.png"
    edited = copies / f".copy3-{uuid4().hex}.txt"
    unknown = copies / f".copy4-{uuid4().hex}.txt"
    attachment = attachments / ".copy1.txt"
    original = {
        text: b"temporary text",
        image: b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="),
        edited: b"original",
    }
    keep = {edited: b"modified", unknown: b"untracked", attachment: b"attachment"}
    for path, content in {**original, **keep}.items():
        with path.open("xb") as out:
            out.write(content)
        assert path.read_bytes() == content, path.name

    # The receipt predates the same-length edit. Attachments never enter the temporary map.
    cache["temporary"] = {path.name: sha256(content).hexdigest() for path, content in original.items()}
    cache["next_sequence"] = 4
    durable["next_sequence"] = 2
    for folder, manifest in [(copies, cache), (attachments, durable)]:
        with tempfile.NamedTemporaryFile(dir=folder, delete=False) as staged:
            staged.write(json.dumps(manifest).encode())
        os.replace(staged.name, folder / ".openless-copy.json")

    def verify():
        reference_manifest(copies, 4)
        reference_manifest(attachments, 2)
        for path in (text, image):
            assert not os.path.lexists(path), f"temporary copy survived startup: {path.name}"
        for path, expected in keep.items():
            assert path.is_file() and not path.is_symlink() and path.read_bytes() == expected, path.name
        print("PASS: restart cleared temporary text and image, retained edited and untracked copies and attachment")

    return verify


def fixture_partitions(executable):
    # The DMG check has already validated the signature. Grant this one
    # synthetic item to the exact ad-hoc release and Apple's security tool.
    details = subprocess.run(["/usr/bin/codesign", "-dvvv", executable],
                             check=True, capture_output=True, text=True, timeout=15).stderr
    assert "Signature=adhoc" in details.splitlines()
    assert "Identifier=com.openless.app" in details.splitlines()
    digest, = re.findall(r"^CDHash=([0-9a-f]{40})$", details, re.MULTILINE)
    return f"apple-tool:,cdhash:{digest}"


@contextmanager
def test_keychain(executable, home, upgrade):
    folder = home / "Library/Keychains"
    folder.mkdir(parents=True, exist_ok=True)
    keychain = folder / f"openless-qa-{secrets.token_hex(8)}.keychain-db"
    password = secrets.token_hex(32)
    marker = secrets.token_hex(24)
    account = ["-a", "credentials.v2", "-s", "com.openless.app"]
    tool = "/usr/bin/security"

    def security(*args):
        try:
            result = subprocess.run([tool, *args], capture_output=True, text=True, timeout=15)
        except subprocess.TimeoutExpired:
            # The command arguments can include the disposable password or fixture.
            raise RuntimeError(f"temporary keychain {args[0]} timed out") from None
        if result.returncode:
            if args == ("default-keychain", "-d", "user") and (
                "A default keychain could not be found" in result.stderr
            ):
                return ""
            raise RuntimeError(f"temporary keychain {args[0]} failed ({result.returncode})")
        return result.stdout.strip().strip('"')

    def verify(expected=""):
        if not upgrade:
            return True
        # Updating the password can replace its signing partitions. Inspect a
        # private copy so the observer never grants the app access on restart.
        assert keychain.is_file() and not keychain.is_symlink()
        original = keychain.read_bytes()
        with tempfile.TemporaryDirectory(prefix="openless-qa-view-", dir=folder) as temp:
            view = Path(temp) / "observer.keychain-db"
            with view.open("xb") as out:
                out.write(original)
            view.chmod(0o600)
            assert not view.samefile(keychain)
            security("set-generic-password-partition-list", *account,
                     "-S", "apple-tool:", "-k", password, view)
            saved = json.loads(security("find-generic-password", *account, "-w", view))
        assert keychain.read_bytes() == original, "observer changed the application's keychain"
        assert Path(security("default-keychain", "-d", "user")).samefile(keychain)
        assert saved["web_search"] == marker, "unrelated synthetic credential changed"
        return saved["active"]["asr"] == expected

    previous = security("default-keychain", "-d", "user")
    assert not previous or Path(previous).is_file()
    assert not os.path.lexists(keychain)
    security("create-keychain", "-p", password, keychain)
    try:
        security("unlock-keychain", "-p", password, keychain)
        security("default-keychain", "-d", "user", "-s", keychain)
        assert Path(security("default-keychain", "-d", "user")).samefile(keychain)
        if upgrade:
            data = {"version": 2, "active": {"asr": "local-whisper"}, "web_search": marker}
            security("add-generic-password", *account, "-w", json.dumps(data),
                     "-T", executable, "-T", tool, keychain)
            # Trusted applications and the signing partition list are distinct
            # checks. Never change permissions on the runner's login keychain.
            security("set-generic-password-partition-list", *account,
                     "-S", fixture_partitions(executable), "-k", password, keychain)
            assert verify("local-whisper"), "test credential was not staged"
            print("PASS: staged one synthetic item for the verified installed executable")
        yield verify
    finally:
        try:
            if previous:
                security("default-keychain", "-d", "user", "-s", previous)
            else:
                security("default-keychain", "-d", "user", "-s")
        finally:
            security("delete-keychain", keychain)
        assert not os.path.lexists(keychain)
        restored = security("default-keychain", "-d", "user")
        if previous:
            assert restored and Path(restored).samefile(previous)
        else:
            assert not restored
        print("PASS: removed test keychain and verified original user default")


def startup_state(log):
    data = log.read_bytes()
    return {
        "host": b"Startup Host " in data,
        "core": b"Startup Core " in data,
        "profile": b"Startup Data " in data,
        "reading_keychain": b"[vault-access] macOS native read" in data,
        "single_item": b"credential source: credentials.v2" in data,
        "empty_vault": b"credential source: empty" in data,
        "write_rejected": b"macOS primary write rejected" in data,
        "read_timeout": b"timed out before changing saved credentials" in data,
        "commit_timeout": b"stopped responding during commit" in data,
        "decode_error": b"credential payload could not be decoded" in data,
        "credential_error": b"credential migration will retry" in data,
        "startup_error": b"Core startup:" in data,
    }


def process_sample(pid):
    # BSD ps reports the resident set in KiB and cumulative user + system CPU time.
    row = subprocess.check_output(
        ["/bin/ps", "-p", str(pid), "-o", "rss=", "-o", "time="], text=True, timeout=5,
    ).split()
    seconds = 0.0
    for part in row[1].split(":"):
        seconds = seconds * 60 + float(part)
    return int(row[0]), seconds


def launch(executable, log, database, verify_credentials, verify_references):
    assert not ENDPOINT.exists(), "unexpected existing single-instance endpoint"
    env = dict(os.environ, RUST_LOG="warn,openless_core::startup=debug,openless::persistence::credentials=info")
    started = time.monotonic()
    with log.open("wb") as stderr:
        process = subprocess.Popen([executable], env=env, stdout=subprocess.DEVNULL, stderr=stderr)
    try:
        deadline = time.monotonic() + 35
        while True:
            if process.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("installed application did not open the expected database and socket")
            if database.is_file() and ENDPOINT.is_socket() and subprocess.run(
                ["lsof", "-nP", "-a", "-p", str(process.pid), str(database)],
                stdout=subprocess.DEVNULL, timeout=5,
            ).returncode == 0:
                break
            time.sleep(0.2)
        socket_seconds = time.monotonic() - started
        owner = ENDPOINT.stat().st_ino
        # The store and instance socket exist before the startup worker finishes
        # reading the Keychain. Let the credential worker reach its own deadline.
        deadline = time.monotonic() + 60
        while True:
            state = startup_state(log)
            if process.poll() is not None or state["credential_error"] or state["startup_error"]:
                raise RuntimeError(f"application startup failed: {state}")
            if state["core"] and verify_credentials():
                print("PASS: application reached Core startup and credential checks", state)
                break
            if time.monotonic() >= deadline:
                raise RuntimeError(f"application readiness or credential commit timed out: {state}")
            time.sleep(0.5)
        ready_seconds = time.monotonic() - started
        rss_start, cpu_start = process_sample(process.pid)
        idle_start = time.monotonic()
        time.sleep(2)
        rss_end, cpu_end = process_sample(process.pid)
        elapsed = time.monotonic() - idle_start
        print("RESOURCE", log.stem, json.dumps({
            "socket_and_database_ms": round(socket_seconds * 1000),
            "verified_ready_ms": round(ready_seconds * 1000),
            "rss_before_kib": rss_start, "rss_after_kib": rss_end,
            "idle_sample_s": round(elapsed, 3),
            "single_core_cpu_percent": round(100 * (cpu_end - cpu_start) / elapsed, 2),
        }))
        assert database.resolve(strict=True) == database, "redirected application database"
        assert b"[references] startup:" not in log.read_bytes(), "reference store failed to initialize"
        assert not os.path.lexists(Path.home() / ".openless"), "startup created legacy OpenLess files"
        if verify_references:
            verify_references()
        for _ in range(5):
            subprocess.run([executable, "--cancel-dictation"], check=True, timeout=10)
            assert process.poll() is None, "the owning process exited during intent transfer"
            assert ENDPOINT.stat().st_ino == owner, "intent replaced the owning instance"
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
    if ENDPOINT.exists():
        assert ENDPOINT.is_socket() and ENDPOINT.stat().st_ino == owner
        ENDPOINT.unlink()
    assert b"credential migration will retry" not in log.read_bytes(), "macOS credential migration failed"


def main(executable, root):
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or not __debug__:
        raise RuntimeError("this check requires a disposable hosted Mac and Python assertions")
    # Security.framework uses the login session's home for its user domain.
    # Keep that home intact and start each case without any OpenLess profile.
    home = Path.home()
    data = home / "Library/Application Support/OpenLess"
    copies = home / "Library/Caches/OpenLess/copy"
    assert not os.path.lexists(home / ".openless"), "this login already contains legacy OpenLess files"
    for profile in ("fresh", "beta2"):
        for folder in (data, copies):
            assert folder.resolve() == folder, f"redirected application directory: {folder}"
        assert not os.path.lexists(data), "this login already contains OpenLess data"
        assert not os.path.lexists(copies), "this login already contains OpenLess clipboard copies"
        verify_references = None
        database = data / "openless.sqlite3"
        fixture = seed(database) if profile == "beta2" else None
        with test_keychain(executable, home, bool(fixture)) as verify_credentials:
            for turn in range(2):
                log = root / f"{profile}-{turn}.log"
                launch(executable, log, database, verify_credentials, verify_references)
                assert not os.path.lexists(home / ".openless"), "installed DMG created legacy OpenLess files"
                if fixture:
                    assert startup_state(log)["single_item"], "application did not load the synthetic item"
                assert verify_credentials(), "retired credential selection returned after exit"
                if fixture:
                    print("PASS: checked persisted synthetic item without modifying the application keychain")
                with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
                    assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
                    assert not db.execute("PRAGMA foreign_key_check").fetchall()
                    if fixture:
                        verify_preserved(db, fixture)
                if turn == 0:
                    verify_references = seed_references(copies, data / "References")
                print(f"PASS: installed DMG {profile} launch {turn + 1}, five single-instance cancellations, intact SQLite")
        if fixture:
            print("PASS: synthetic Beta.2 history, preferences, dictionary and recording preserved")
            print("PASS: isolated macOS Keychain migration removed the retired ASR selection and retained the synthetic credential")
        copies.rename(root / f"{profile}-copies")
        data.rename(root / profile)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]))
