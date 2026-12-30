#!/usr/bin/env python3
"""Run the opt-in Rust lifecycle test against a staged, disposable cloud-sync release.

From the workspace root:
  (cd services/cloud-sync && CARGO_TARGET_DIR=target cargo build --release --locked)
  python3 crates/core/tests/local_cloud_sync.py [--release]
Only the identity broker is simulated. All DAV requests go to the real service.
"""
import argparse
import contextlib
import http.client
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[3]
SERVICE = ROOT / "services/cloud-sync"
sys.dont_write_bytecode = True
sys.path.insert(0, str(SERVICE / "scripts"))
import smoke_local  # noqa: E402


class Relay(http.server.BaseHTTPRequestHandler):
    """Forward the SDK's DAV requests. Never log paths, headers, or bodies."""

    def log_message(self, *args):
        pass

    def reply(self, status, data=b"", headers=()):
        self.send_response(status)
        for key, value in headers:
            if key.lower() in {"content-type", "etag", "retry-after"}:
                self.send_header(key, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def grant(self, fields):
        self.reply(200, json.dumps(fields).encode(), [("Content-Type", "application/json")])

    def handle_request(self):
        env = self.server.fixture
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        bearer = self.headers.get("Authorization", "")
        if (self.command, self.path) == ("GET", "/auth/sync/capabilities"):
            return self.grant(dict(protocol="openless-webdav-e2ee-v1", davBasePath="/dav/",
                                   authMethods=["github_token"], githubClientId="fixture",
                                   maxObjectBytes=16 << 20, tokenTtlSeconds=900))
        if (self.command, self.path) == ("POST", "/auth/sync/github"):
            if json.loads(data)["githubAccessToken"] != "fixture-github":
                return self.reply(401)
            token = secrets.token_urlsafe(32)
            env.grants += 1
            env.sessions.add("Bearer " + token)
            return self.grant(dict(session_id=f"session-{env.grants}", accessToken=token,
                                   tenantId=env.tenant, expiresAt=int(time.time()) + 900,
                                   davRootUrl=env.origin + env.mount))
        if (self.command, self.path) == ("DELETE", "/auth/sync/session"):
            if bearer not in env.sessions:
                return self.reply(401)
            env.sessions.remove(bearer)
            env.logouts += 1
            return self.reply(204)
        if not self.path.startswith(env.mount):
            return self.reply(404)
        official = bearer in env.sessions
        if not official and bearer != "Bearer " + env.token:
            return self.reply(401)
        if official and env.offline.exists():
            self.close_connection = True
            return
        if self.command == "PUT":
            env.check(data, "DAV PUT")
            with env.count_lock:
                env.puts += 1
        headers = {key: value for key, value in self.headers.items()
                   if key.lower() in {"content-type", "if-none-match", "if-match", "depth"}}
        headers["Authorization"] = "Bearer " + env.token
        with contextlib.closing(http.client.HTTPConnection("127.0.0.1", env.port, timeout=10)) as upstream:
            upstream.request(self.command, self.path, data, headers)
            response = upstream.getresponse()
            body = response.read()
            # Lose the success response *after* the real conditional write committed.
            if (official and self.command == "PUT" and "If-Match" in self.headers
                    and response.status == 204 and env.arm.exists()):
                env.arm.rename(env.offline)
                env.lost += 1
                self.close_connection = True
                return
            self.reply(response.status, body, response.getheaders())

    do_GET = do_POST = do_DELETE = do_MKCOL = do_PROPFIND = do_PUT = handle_request


class Fixture:
    def __init__(self, root):
        self.root = root
        self.port = smoke_local.free_port()
        self.token = secrets.token_urlsafe(32)
        self.tenant = secrets.token_hex(16)
        self.mount = f"/dav/{self.tenant}/"
        self.database = root / "cloud.sqlite"
        self.audit = root / "audit.log"
        self.arm, self.offline = root / "arm", root / "offline"
        self.sessions = set()
        self.count_lock = threading.Lock()
        self.grants = self.logouts = self.lost = self.puts = 0
        self.canaries = {
            "history": "fixture-private-transcript",
            "word": "OpenLess-private-word-" + secrets.token_hex(8),
            "key": "fixture-private-provider-key",
            "style": "Team minutes " + secrets.token_hex(8),
            "audio": "local-audio-fixture",
            "static_token": self.token,
        }
        self.patterns = [(label, value.encode(fmt)) for label, value in self.canaries.items()
                         for fmt in ("utf-8", "utf-16le", "utf-16be")]

    def check(self, data, source):
        for label, marker in self.patterns:
            if marker in data:
                raise AssertionError(f"plaintext {label} in {source}")

    def scan(self, phase):
        files = sorted(self.root.iterdir())
        assert self.database in files and self.audit in files
        for path in files:
            data = path.read_bytes()
            self.check(data, path.name)
            offsets = sum(max(len(data) - len(pattern) + 1, 0) for _, pattern in self.patterns)
            print(f"SCAN phase={phase} file={path.name} bytes={len(data)} "
                  f"patterns={len(self.patterns)} offsets={offsets} hits=0", flush=True)

    @contextlib.contextmanager
    def service(self, binary, cfg):
        # Include both output streams in the audit and wait for the final SQLite checkpoint.
        with self.audit.open("wb") as log, subprocess.Popen(
            [binary], env=cfg, stdout=log, stderr=subprocess.STDOUT
        ) as process:
            try:
                for _ in range(100):
                    if process.poll() is not None:
                        raise RuntimeError("local service exited during startup")
                    try:
                        smoke_local.request(self.port, "GET", "/healthz", 200)
                        break
                    except OSError:
                        time.sleep(0.05)
                else:
                    raise RuntimeError("local service did not become ready")
                yield
            finally:
                if process.poll() is None:
                    process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    raise

    def run(self, staged, release):
        cfg = dict(BIND_ADDR=f"127.0.0.1:{self.port}", DATABASE_PATH=str(self.database),
                   AUTH_MODE="static", STATIC_TOKEN=self.token, STATIC_TENANT_ID=self.tenant,
                   STORAGE_KEY_HEX=secrets.token_hex(32), PUBLIC_ORIGIN="https://127.0.0.1",
                   SOURCE_ARCHIVE=str(staged / "source.tar.gz"), SOURCE_REVISION="local-test")
        with self.service(staged / "openless-cloud-sync", cfg), http.server.ThreadingHTTPServer(
            ("127.0.0.1", 0), Relay
        ) as relay:
            relay.fixture = self
            self.origin = f"http://127.0.0.1:{relay.server_port}"
            thread = threading.Thread(target=relay.serve_forever, daemon=True)
            thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if key.lower() not in {"http_proxy", "https_proxy", "all_proxy"}}
                env.update(OPENLESS_TEST_PORT=str(relay.server_port), OPENLESS_TEST_ROOT=str(self.root),
                           OPENLESS_TEST_TENANT=self.tenant, NO_PROXY="127.0.0.1,localhost",
                           **{"OPENLESS_TEST_" + k.upper(): v for k, v in self.canaries.items()})
                profile = ["--release"] if release else []
                subprocess.run(["cargo", "test", *profile, "--locked", "-p", "openless-core",
                                "--lib", "real_local_cloud_lifecycle", "--", "--ignored", "--nocapture"],
                               cwd=ROOT, env=env, check=True, timeout=900)
            finally:
                relay.shutdown()
                thread.join()
            assert self.grants == 2 and self.logouts == 1 and self.lost == 1 and self.puts > 10
            print(f"RELAY grants={self.grants} logouts={self.logouts} committed_acks_lost={self.lost} "
                  f"puts={self.puts} plaintext_hits=0")
            self.scan("live")
        self.scan("stopped")
        entries = self.audit.read_bytes().splitlines()
        assert entries and all(re.fullmatch(rb"[1-5][0-9]{2} (dav|auth|health|other) [0-9]+", line)
                               for line in entries)
        # Require a completed checkpoint after shutdown so the read-only observer
        # sees every commit without needing write access to SQLite sidecars.
        wal = self.database.with_name(self.database.name + "-wal")
        assert not wal.exists() or wal.stat().st_size == 0, "server left an uncheckpointed WAL"
        uri = self.database.as_uri() + "?mode=ro&immutable=1"
        with contextlib.closing(sqlite3.connect(uri, uri=True)) as db:
            assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
            count, size, sealed = db.execute(
                "SELECT count(*), sum(size), sum(length(sealed_body)) "
                "FROM objects WHERE sealed_body IS NOT NULL").fetchone()
            assert count > 0 and sealed > size > 0
            print(f"SERVER objects={count} payload_bytes={size} sealed_bytes={sealed} "
                  f"audit_entries={len(entries)} integrity=ok")


def main():
    parser = argparse.ArgumentParser(description="Test OpenLess clients with a local cloud-sync release")
    parser.add_argument("--release", action="store_true", help="build the Rust clients in release mode")
    args = parser.parse_args()
    if not __debug__:
        raise RuntimeError("Tests require Python assertions")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        subprocess.run(["bash", "scripts/install_server.sh", "--stage", str(root / "stage")],
                       cwd=SERVICE, check=True)
        (root / "data").mkdir()
        Fixture(root / "data").run(root / "stage/opt/openless-webdav", args.release)


if __name__ == "__main__":
    main()
