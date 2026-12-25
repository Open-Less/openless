#!/usr/bin/env python3
"""Independent Python V2 envelope generator and verifier for OpenLess interop tests.

Only calls mature library public APIs:
  - pycryptodome==4.8.0 (pure C/Python, no Rust)
  - cryptography==51.0.1 (backed by OpenSSL 4.1.1; used for raw ML-KEM-768
    encapsulate/decapsulate and secondary cross-checks)

Matches crates/sync-protocol/src/{types,crypto,hybrid}.rs and x-wing 0.1.1
(draft-connolly-cfrg-xwing-kem-06).
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import math
import os
from pathlib import Path
import re
import unicodedata

from Crypto.Cipher import ChaCha20_Poly1305
from Crypto.Hash import SHA3_256, SHAKE256
from Crypto.Protocol import DH, KDF
from Crypto.PublicKey import ECC, Hybrid, MLDSA, MLKEM
from Crypto.Signature import eddsa, mldsa
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import (
    ed25519 as ossl_ed25519,
    mldsa as ossl_mldsa,
    mlkem as ossl_mlkem,
    x25519 as ossl_x25519,
)
from cryptography.hazmat.primitives.kdf.argon2 import Argon2id as OsslArgon2id
from cryptography.hazmat.primitives.kdf.hkdf import HKDF as OsslHKDF

PROTOCOL_VERSION = 2
PAYLOAD_SCHEMA_VERSION = 1
CRYPTO_PROFILE = "openless-hybrid-v2"
AEAD_NAME = "xchacha20poly1305-ietf"
CODEC_NAME = "ol-json-pad64k-v2"
PAD_BLOCK_BYTES = 65_536
MAX_PLAINTEXT_JSON_BYTES = 15 * 1024 * 1024
MAX_PADDED_BYTES = 16 * 1024 * 1024
X_WING_LABEL = b"\\.//^\\"  # 6 bytes: 0x5c2e2f2f5e5c (\.//^\)
ML_KEM_CT_SIZE = 1088
X25519_KEY_SIZE = 32
X_WING_CT_SIZE = 1120
ML_DSA_SIG_SIZE = 3309
ED25519_SIG_SIZE = 64

# Fictional deterministic inputs for the golden fixture.
# Contains decomposed "e" + U+0301 so NFC normalization ("é") is exercised.
FIXTURE_PASSWORD = "Ol-Interop-Cafe\u0301-9274"
FIXTURE_PLAINTEXT = json.dumps(
    {
        "schemaVersion": 1,
        "exportedAt": "2026-12-25T12:00:00Z",
        "sourceDevice": {
            "id": "interop-device-0001",
            "os": "linux",
            "arch": "x86_64",
            "appVersion": "0.0.0-interop",
        },
        "documents": [],
        "tombstones": [],
    },
    separators=(",", ":"),
    ensure_ascii=True,
)
FIXTURE_OWNER_GITHUB_ID = "123456789"
FIXTURE_VAULT_ID = "11111111-2222-4333-8444-555555555555"
FIXTURE_KEY_ID = "22222222-3333-4444-9555-666666666666"
FIXTURE_OPERATION_ID = "33333333-4444-4555-a666-777777777777"

UUID_V4_RE = re.compile(
    r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$"
)
POS_INT_RE = re.compile(r"^[1-9][0-9]{0,19}$")
REV_RE = re.compile(r"^(0|[1-9][0-9]{0,19})$")
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
B64URL_RE = re.compile(r"^[A-Za-z0-9_-]+$")


def b64u_encode(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def b64u_decode(text: str, exact_len: int | None = None) -> bytes:
    if not text or not B64URL_RE.fullmatch(text):
        raise ValueError("non-canonical base64url characters")
    pad = "=" * ((4 - len(text) % 4) % 4)
    raw = base64.urlsafe_b64decode(text + pad)
    if b64u_encode(raw) != text:
        raise ValueError("non-canonical base64url padding bits")
    if exact_len is not None and len(raw) != exact_len:
        raise ValueError(f"expected {exact_len} bytes, got {len(raw)}")
    return raw


def compact_json(value: object) -> bytes:
    return json.dumps(value, separators=(",", ":"), ensure_ascii=True).encode("utf-8")


def normalize_password(password: str) -> bytes:
    if len(password.encode("utf-8")) > 4096:
        raise ValueError("password exceeds byte limit")
    normalized = unicodedata.normalize("NFC", password)
    encoded = normalized.encode("utf-8")
    if not (12 <= len(normalized) <= 128) or len(encoded) > 512:
        raise ValueError("password length outside policy")
    has_lower = any(b"a"[0] <= b <= b"z"[0] for b in encoded)
    has_upper = any(b"A"[0] <= b <= b"Z"[0] for b in encoded)
    has_digit = any(b"0"[0] <= b <= b"9"[0] for b in encoded)
    if not (has_lower and has_upper and has_digit):
        raise ValueError("password missing required ASCII character class")
    return encoded


def derive_root_key(password: str, salt: bytes, *, cross_check: bool) -> bytes:
    pw_bytes = normalize_password(password)
    key = KDF.argon2(
        pw_bytes,
        32,
        salt=salt,
        time_cost=3,
        memory_cost=65_536,
        lanes=4,
        variant=KDF.Argon2Variant.ARGON2ID,
    )
    if cross_check:
        ossl_key = OsslArgon2id(
            salt=salt,
            length=32,
            iterations=3,
            lanes=4,
            memory_cost=65_536,
        ).derive(pw_bytes)
        if key != ossl_key:
            raise ValueError("Argon2id mismatch between pycryptodome and OpenSSL")
    return key


def hkdf_sha3_256(ikm: bytes, salt: bytes, info: bytes, *, cross_check: bool) -> bytes:
    out = KDF.HKDF(ikm, 32, salt, SHA3_256, context=info)
    if cross_check:
        ossl_out = OsslHKDF(
            algorithm=hashes.SHA3_256(),
            length=32,
            salt=salt,
            info=info,
        ).derive(ikm)
        if out != ossl_out:
            raise ValueError(f"HKDF-SHA3-256 mismatch for info={info!r}")
    return out


def epoch_salt(snapshot: dict) -> bytes:
    return compact_json(
        [
            "openless-cloud-sync",
            PROTOCOL_VERSION,
            "epoch",
            snapshot["ownerGithubId"],
            snapshot["vaultId"],
            snapshot["keyId"],
            snapshot["kdf"]["salt"],
        ]
    )


def build_aad(snapshot: dict) -> bytes:
    kdf = snapshot["kdf"]
    return compact_json(
        [
            "openless-cloud-sync",
            PROTOCOL_VERSION,
            "snapshot",
            snapshot["ownerGithubId"],
            snapshot["vaultId"],
            snapshot["keyId"],
            snapshot["baseRevision"],
            snapshot["revision"],
            snapshot["operationId"],
            snapshot["kind"],
            snapshot["payloadSchemaVersion"],
            CRYPTO_PROFILE,
            kdf["name"],
            kdf["version"],
            kdf["memoryKiB"],
            kdf["iterations"],
            kdf["parallelism"],
            kdf["salt"],
            AEAD_NAME,
            CODEC_NAME,
            snapshot["nonce"],
            snapshot["kemCiphertext"],
            snapshot.get("parentSha256"),
        ]
    )


def derive_epoch_seeds(root_key: bytes, snapshot: dict, *, cross_check: bool) -> tuple[bytes, bytes, bytes]:
    salt = epoch_salt(snapshot)
    kem_seed = hkdf_sha3_256(root_key, salt, b"openless/v2/x-wing", cross_check=cross_check)
    ml_seed = hkdf_sha3_256(root_key, salt, b"openless/v2/ml-dsa-65", cross_check=cross_check)
    ed_seed = hkdf_sha3_256(root_key, salt, b"openless/v2/ed25519", cross_check=cross_check)
    return kem_seed, ml_seed, ed_seed


def xwing_expand_draft06(kem_seed: bytes, *, cross_check: bool) -> tuple[bytes, bytes, bytes, bytes]:
    """Expand a 32-byte X-Wing seed per draft-connolly-cfrg-xwing-kem-06."""
    expanded = SHAKE256.new(kem_seed).read(96)
    ml_seed, x_sk = expanded[:64], expanded[64:]
    ml_priv = ossl_mlkem.MLKEM768PrivateKey.from_seed_bytes(ml_seed)
    ml_pk = ml_priv.public_key().public_bytes_raw()
    x_pk = ECC.construct(curve="curve25519", seed=x_sk).public_key().export_key(format="raw")
    if cross_check:
        if MLKEM.construct(param_set=MLKEM.ML_KEM_768, seed=ml_seed).ek != ml_pk:
            raise ValueError("ML-KEM-768 public key mismatch between pycryptodome and OpenSSL")
        ossl_x_pk = ossl_x25519.X25519PrivateKey.from_private_bytes(x_sk).public_key().public_bytes_raw()
        if ossl_x_pk != x_pk:
            raise ValueError("X25519 public key mismatch between pycryptodome and OpenSSL")
        hybrid_pk = Hybrid.construct(param_set=Hybrid.MLKEM768_X25519, sk=kem_seed).pk
        if hybrid_pk != ml_pk + x_pk:
            raise ValueError("X-Wing public key mismatch against pycryptodome Hybrid.MLKEM768_X25519")
    return ml_seed, x_sk, ml_pk, x_pk


def xwing_combiner_draft06(ss_m: bytes, ss_x: bytes, ct_x: bytes, pk_x: bytes) -> bytes:
    if ss_x == b"\x00" * X25519_KEY_SIZE:
        raise ValueError("non-contributory X25519 shared secret rejected")
    return SHA3_256.new(ss_m + ss_x + ct_x + pk_x + X_WING_LABEL).digest()


def message_key(shared: bytes, aad: bytes, *, cross_check: bool) -> bytes:
    salt = SHA3_256.new(aad).digest()
    return hkdf_sha3_256(shared, salt, b"openless/v2/payload", cross_check=cross_check)


def signature_message(aad: bytes, ciphertext_sha256_hex: str) -> bytes:
    return SHA3_256.new(
        b"openless/v2/signature\x00" + aad + ciphertext_sha256_hex.encode("ascii")
    ).digest()


def padded_length(plaintext_len: int) -> int:
    if plaintext_len == 0 or plaintext_len > MAX_PLAINTEXT_JSON_BYTES:
        raise ValueError("plaintext size outside protocol limit")
    length = math.ceil((plaintext_len + 4) / PAD_BLOCK_BYTES) * PAD_BLOCK_BYTES
    if length > MAX_PADDED_BYTES:
        raise ValueError("padded frame exceeds protocol limit")
    return length


def encode_frame(plaintext: bytes) -> bytes:
    total = padded_length(len(plaintext))
    padding = os.urandom(total - 4 - len(plaintext))
    return len(plaintext).to_bytes(4, "big") + plaintext + padding


def decode_frame(frame: bytes) -> bytes:
    if len(frame) < PAD_BLOCK_BYTES or len(frame) > MAX_PADDED_BYTES or len(frame) % PAD_BLOCK_BYTES != 0:
        raise ValueError("invalid padded frame length")
    count = int.from_bytes(frame[:4], "big")
    if count == 0 or count > MAX_PLAINTEXT_JSON_BYTES or count > len(frame) - 4:
        raise ValueError("invalid frame plaintext length")
    if padded_length(count) != len(frame):
        raise ValueError("non-minimal padded frame length")
    return frame[4 : 4 + count]


def validate_document_set(plaintext: str) -> None:
    if compact_json(json.loads(plaintext)).decode("utf-8") != plaintext:
        raise ValueError("plaintext must be compact valid JSON")
    doc = json.loads(plaintext)
    expected_keys = {"schemaVersion", "exportedAt", "sourceDevice", "documents", "tombstones"}
    if set(doc.keys()) != expected_keys:
        raise ValueError("unexpected DocumentSet keys")
    if doc["schemaVersion"] != 1 or not doc["exportedAt"].endswith("Z"):
        raise ValueError("invalid DocumentSet header")
    src = doc["sourceDevice"]
    if set(src.keys()) != {"id", "os", "arch", "appVersion"} or not all(
        isinstance(src[k], str) and src[k] for k in src
    ):
        raise ValueError("invalid sourceDevice")
    if doc["documents"] != [] or doc["tombstones"] != []:
        raise ValueError("golden fixture expects empty documents and tombstones")


def generate_fixture(output_path: Path) -> None:
    if FIXTURE_PASSWORD == unicodedata.normalize("NFC", FIXTURE_PASSWORD):
        raise ValueError("fixture password must exercise NFC normalization")
    validate_document_set(FIXTURE_PLAINTEXT)

    salt = os.urandom(16)
    nonce = os.urandom(24)
    snapshot: dict = {
        "protocolVersion": PROTOCOL_VERSION,
        "payloadSchemaVersion": PAYLOAD_SCHEMA_VERSION,
        "ownerGithubId": FIXTURE_OWNER_GITHUB_ID,
        "vaultId": FIXTURE_VAULT_ID,
        "keyId": FIXTURE_KEY_ID,
        "baseRevision": "0",
        "revision": "1",
        "operationId": FIXTURE_OPERATION_ID,
        "kind": "create",
        "cryptoProfile": CRYPTO_PROFILE,
        "kdf": {
            "name": "argon2id",
            "version": 19,
            "memoryKiB": 65_536,
            "iterations": 3,
            "parallelism": 4,
            "salt": b64u_encode(salt),
        },
        "aead": AEAD_NAME,
        "codec": CODEC_NAME,
        "nonce": b64u_encode(nonce),
        "kemCiphertext": "",
        "mlDsaSignature": "",
        "ed25519Signature": "",
        "ciphertext": "",
        "ciphertextSha256": "",
    }

    root_key = derive_root_key(FIXTURE_PASSWORD, salt, cross_check=True)
    kem_seed, ml_seed, ed_seed = derive_epoch_seeds(root_key, snapshot, cross_check=True)
    _ml_key_seed, _x_sk, ml_pk, x_pk = xwing_expand_draft06(kem_seed, cross_check=True)

    # Encapsulate using OpenSSL 4.1.1 ML-KEM-768 + pycryptodome X25519.
    ss_m, ct_m = ossl_mlkem.MLKEM768PublicKey.from_public_bytes(ml_pk).encapsulate()
    eph_priv = ECC.generate(curve="curve25519")
    ct_x = eph_priv.public_key().export_key(format="raw")
    ss_x = DH.key_agreement(
        static_priv=eph_priv,
        eph_pub=DH.import_x25519_public_key(x_pk),
        kdf=lambda z: z,
    )
    shared = xwing_combiner_draft06(ss_m, ss_x, ct_x, x_pk)
    snapshot["kemCiphertext"] = b64u_encode(ct_m + ct_x)

    aad = build_aad(snapshot)
    msg_key = message_key(shared, aad, cross_check=True)
    frame = encode_frame(FIXTURE_PLAINTEXT.encode("utf-8"))
    cipher = ChaCha20_Poly1305.new(key=msg_key, nonce=nonce)
    cipher.update(aad)
    ciphertext, tag = cipher.encrypt_and_digest(frame)
    framed_ct = ciphertext + tag
    snapshot["ciphertext"] = b64u_encode(framed_ct)
    snapshot["ciphertextSha256"] = hashlib.sha256(framed_ct).hexdigest()

    sig_msg = signature_message(aad, snapshot["ciphertextSha256"])
    ml_key = MLDSA.construct(param_set=MLDSA.ML_DSA_65, seed=ml_seed)
    ml_sig = mldsa.new(ml_key, deterministic=True).sign(sig_msg)
    ed_key = eddsa.import_private_key(ed_seed)
    ed_sig = eddsa.new(ed_key, "rfc8032").sign(sig_msg)
    snapshot["mlDsaSignature"] = b64u_encode(ml_sig)
    snapshot["ed25519Signature"] = b64u_encode(ed_sig)

    fixture = {
        "password": FIXTURE_PASSWORD,
        "plaintext": FIXTURE_PLAINTEXT,
        "snapshot": snapshot,
    }
    verify_fixture_dict(fixture)
    output_path.write_text(json.dumps(fixture, ensure_ascii=True, indent=2) + "\n", encoding="utf-8")
    print(f"Generated and verified {output_path}")


def verify_fixture_dict(fixture: dict) -> None:
    if set(fixture.keys()) != {"password", "plaintext", "snapshot"}:
        raise ValueError("fixture must contain exactly password, plaintext, snapshot")

    password = fixture["password"]
    plaintext = fixture["plaintext"]
    snapshot = fixture["snapshot"]

    if password == unicodedata.normalize("NFC", password):
        raise ValueError("expected fixture password to contain non-NFC sequence")
    validate_document_set(plaintext)

    expected_snapshot_keys = {
        "protocolVersion",
        "payloadSchemaVersion",
        "ownerGithubId",
        "vaultId",
        "keyId",
        "baseRevision",
        "revision",
        "operationId",
        "kind",
        "cryptoProfile",
        "kdf",
        "aead",
        "codec",
        "nonce",
        "kemCiphertext",
        "mlDsaSignature",
        "ed25519Signature",
        "ciphertext",
        "ciphertextSha256",
    }
    if set(snapshot.keys()) != expected_snapshot_keys:
        raise ValueError("unexpected snapshot keys (parentSha256 must be omitted for create)")
    if snapshot["protocolVersion"] != PROTOCOL_VERSION or snapshot["payloadSchemaVersion"] != PAYLOAD_SCHEMA_VERSION:
        raise ValueError("unsupported protocol/schema version")
    if snapshot["cryptoProfile"] != CRYPTO_PROFILE or snapshot["aead"] != AEAD_NAME or snapshot["codec"] != CODEC_NAME:
        raise ValueError("unsupported crypto profile, AEAD, or codec")
    if snapshot["kind"] != "create" or snapshot["baseRevision"] != "0" or snapshot["revision"] != "1":
        raise ValueError("expected kind=create, baseRevision=0, revision=1")
    if not POS_INT_RE.fullmatch(snapshot["ownerGithubId"]):
        raise ValueError("invalid ownerGithubId")
    for field in ("vaultId", "keyId", "operationId"):
        if not UUID_V4_RE.fullmatch(snapshot[field]):
            raise ValueError(f"invalid UUIDv4 in {field}")
    if not REV_RE.fullmatch(snapshot["baseRevision"]) or not REV_RE.fullmatch(snapshot["revision"]):
        raise ValueError("invalid revision wire format")

    kdf = snapshot["kdf"]
    if set(kdf.keys()) != {"name", "version", "memoryKiB", "iterations", "parallelism", "salt"}:
        raise ValueError("unexpected kdf keys")
    if (
        kdf["name"] != "argon2id"
        or kdf["version"] != 19
        or kdf["memoryKiB"] != 65_536
        or kdf["iterations"] != 3
        or kdf["parallelism"] != 4
    ):
        raise ValueError("unexpected kdf parameters")

    salt = b64u_decode(kdf["salt"], 16)
    nonce = b64u_decode(snapshot["nonce"], 24)
    kem_ct = b64u_decode(snapshot["kemCiphertext"], X_WING_CT_SIZE)
    ml_sig = b64u_decode(snapshot["mlDsaSignature"], ML_DSA_SIG_SIZE)
    ed_sig = b64u_decode(snapshot["ed25519Signature"], ED25519_SIG_SIZE)
    framed_ct = b64u_decode(snapshot["ciphertext"])
    if not HEX64_RE.fullmatch(snapshot["ciphertextSha256"]):
        raise ValueError("invalid ciphertextSha256 hex format")
    if len(framed_ct) < PAD_BLOCK_BYTES + 16 or (len(framed_ct) - 16) % PAD_BLOCK_BYTES != 0:
        raise ValueError("invalid ciphertext framing")
    if hashlib.sha256(framed_ct).hexdigest() != snapshot["ciphertextSha256"]:
        raise ValueError("ciphertextSha256 mismatch")

    root_key = derive_root_key(password, salt, cross_check=True)
    kem_seed, ml_seed, ed_seed = derive_epoch_seeds(root_key, snapshot, cross_check=True)
    ml_key_seed, x_sk, _ml_pk, x_pk = xwing_expand_draft06(kem_seed, cross_check=True)

    aad = build_aad(snapshot)
    sig_msg = signature_message(aad, snapshot["ciphertextSha256"])

    # Verify both signatures with pycryptodome and cross-verify with OpenSSL 4.1.1.
    ed_pub = eddsa.import_private_key(ed_seed).public_key()
    eddsa.new(ed_pub, "rfc8032").verify(sig_msg, ed_sig)
    ossl_ed25519.Ed25519PrivateKey.from_private_bytes(ed_seed).public_key().verify(ed_sig, sig_msg)

    ml_dsa_pub = MLDSA.construct(param_set=MLDSA.ML_DSA_65, seed=ml_seed).public_key()
    mldsa.new(ml_dsa_pub).verify(sig_msg, ml_sig)
    ossl_mldsa.MLDSA65PrivateKey.from_seed_bytes(ml_seed).public_key().verify(ml_sig, sig_msg)

    # Decapsulate X-Wing (draft-06) using OpenSSL ML-KEM-768 + pycryptodome X25519.
    ct_m, ct_x = kem_ct[:ML_KEM_CT_SIZE], kem_ct[ML_KEM_CT_SIZE:]
    ss_m = ossl_mlkem.MLKEM768PrivateKey.from_seed_bytes(ml_key_seed).decapsulate(ct_m)
    ss_x = DH.key_agreement(
        static_priv=DH.import_x25519_private_key(x_sk),
        eph_pub=DH.import_x25519_public_key(ct_x),
        kdf=lambda z: z,
    )
    ossl_ss_x = ossl_x25519.X25519PrivateKey.from_private_bytes(x_sk).exchange(
        ossl_x25519.X25519PublicKey.from_public_bytes(ct_x)
    )
    if ss_x != ossl_ss_x:
        raise ValueError("X25519 decapsulation DH mismatch between pycryptodome and OpenSSL")
    shared = xwing_combiner_draft06(ss_m, ss_x, ct_x, x_pk)

    msg_key = message_key(shared, aad, cross_check=True)
    cipher = ChaCha20_Poly1305.new(key=msg_key, nonce=nonce)
    cipher.update(aad)
    frame = cipher.decrypt_and_verify(framed_ct[:-16], framed_ct[-16:])
    recovered = decode_frame(frame)
    if recovered != plaintext.encode("utf-8"):
        raise ValueError("decrypted plaintext does not match fixture plaintext")


def main() -> None:
    parser = argparse.ArgumentParser(description="OpenLess V2 interop fixture tool")
    sub = parser.add_subparsers(dest="command", required=True)
    default_fixture = Path(__file__).with_name("v2.json")

    gen_p = sub.add_parser("generate", help="generate and verify v2.json")
    gen_p.add_argument("path", nargs="?", type=Path, default=default_fixture)

    ver_p = sub.add_parser("verify", help="verify an existing v2.json")
    ver_p.add_argument("path", nargs="?", type=Path, default=default_fixture)

    args = parser.parse_args()
    if args.command == "generate":
        generate_fixture(args.path)
    else:
        fixture = json.loads(args.path.read_text(encoding="utf-8"))
        verify_fixture_dict(fixture)
        print(f"Verified {args.path} OK (pycryptodome + OpenSSL cross-checks passed)")


if __name__ == "__main__":
    main()
