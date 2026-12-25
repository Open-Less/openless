# V2 跨语言互操作固定向量

本目录存放与 Rust 生产实现独立的 OpenLess V2 端到端加密互操作测试向量与复现脚本，对照源码：

- `../src/types.rs`（`SnapshotUpload`、`Kdf`、规范 base64url、长度与哈希校验）
- `../src/crypto.rs`（NFC 口令规范化、Argon2id 参数、规范 AAD、64 KiB 分块填充帧、XChaCha20-Poly1305）
- `../src/hybrid.rs`（`SimpleHkdf<Sha3_256>`、`x-wing 0.1.1` draft-06、ML-DSA-65 + Ed25519 双签名）

## 文件

- `v2.json`：已冻结的 golden fixture，仅含顶层字段 `password`、`plaintext`、`snapshot`。
  - `password`：确定性虚构测试口令 `"Ol-Interop-Cafe\u0301-9274"`（NFD `e` + U+0301，用于验证 NFC 组合后输入 KDF）。
  - `plaintext`：紧凑有效的文档集 JSON 字符串（`schemaVersion=1`，UTC 时间戳，`sourceDevice` 含 `id`/`os`/`arch`/`appVersion`，`documents=[]`，`tombstones=[]`）。
  - `snapshot`：符合 `SnapshotUpload` 的 `kind="create"`、`baseRevision="0"`、`revision="1"` 快照（`parentSha256` 省略，在 AAD 数组中序列化为 `null`）。
- `v2_interop.py`：仅调用成熟库公开官方 API 的独立生成与校验脚本（`generate` / `verify`）。
- `requirements.txt`：锁定版本依赖。

## 依赖与双实现覆盖情况

在 Python `3.11.18`（`darwin/arm64`）上核实并锁定：

- `pycryptodome==4.8.0`：纯 C/Python 实现（不含 Rust）。
- `cryptography==51.0.1`：底层密码引擎为 OpenSSL `4.1.1`（C/ASM，wheel 绑定层为 `pyca/cryptography` 官方 PyO3 绑定）。

各原语在两个 Python 库中的独立覆盖与缺口如下：

| 原语 | 主调用 | 第二库交叉验证 |
| --- | --- | --- |
| Argon2id (v19, m=65536 KiB, t=3, p=4) | `pycryptodome` `Crypto.Protocol.KDF.argon2` | `cryptography` (OpenSSL `4.1.1`) `Argon2id` |
| HKDF-SHA3-256（对应 `SimpleHkdf<Sha3_256>`） | `pycryptodome` `Crypto.Protocol.KDF.HKDF` + `SHA3_256` | `cryptography` (OpenSSL `4.1.1`) `HKDF(SHA3_256)` |
| SHA3-256 / SHAKE256 | `pycryptodome` | Python 标准库 `hashlib` 已核对一致 |
| ML-KEM-768 密钥派生 | `cryptography` (OpenSSL `4.1.1`) `from_seed_bytes` | `pycryptodome` `Crypto.PublicKey.MLKEM.construct` 公钥逐字节一致 |
| ML-KEM-768 原始 `encapsulate`/`decapsulate` | `cryptography` (OpenSSL `4.1.1`) | **无第二 Python 原始 API**：`pycryptodome==4.8.0` 仅通过 HPKE 暴露封装/解封 |
| X25519 公钥派生与 DH | `pycryptodome` `ECC` / `DH.key_agreement` | `cryptography` (OpenSSL `4.1.1`) `X25519PrivateKey` |
| X-Wing (`draft-connolly-cfrg-xwing-kem-06`) | 按 `x-wing 0.1.1` 规范组合上述库 API（`SHAKE256` 96B 扩展 + `SHA3-256(ss_m\|\|ss_x\|\|ct_x\|\|pk_x\|\|"\\.//^\\")`） | 公钥已与 `pycryptodome` `Hybrid.construct(MLKEM768_X25519, sk=...)` 逐字节核对一致；**两库均无独立于 HPKE 的原始 X-Wing `encapsulate`/`decapsulate` API** |
| ML-DSA-65（空上下文） | `pycryptodome` `Crypto.Signature.mldsa` | `cryptography` (OpenSSL `4.1.1`) `MLDSA65PublicKey.verify` |
| Ed25519（RFC 8032） | `pycryptodome` `Crypto.Signature.eddsa` | `cryptography` (OpenSSL `4.1.1`) `Ed25519PublicKey.verify` |
| XChaCha20-Poly1305（24 字节 nonce） | `pycryptodome` `Crypto.Cipher.ChaCha20_Poly1305` | **无第二 Python 库 API**：`cryptography==51.0.1` 的 `ChaCha20Poly1305` 仅支持 12 字节 nonce（已另用 `draft-irtf-cfrg-xchacha` Appendix A.3.1 官方测试向量校验 `pycryptodome` tag 一致） |

`v2.json` 为保存后的已验证随机盐/nonce/填充/临时 X25519/ML-KEM 封装向量；`verify` 过程完全确定且无随机性。

## 复现步骤

将虚拟环境与下载缓存放在系统临时目录，不污染仓库：

```sh
VENV="$(mktemp -d "${TMPDIR:-/tmp}/openless-interop-venv.XXXXXX")"
UV_CACHE="${TMPDIR:-/tmp}/openless-interop-uv-cache"

UV_CACHE_DIR="$UV_CACHE" uv venv --python python3 "$VENV"
UV_CACHE_DIR="$UV_CACHE" uv pip install --python "$VENV/bin/python" -r crates/sync-protocol/interop/requirements.txt

# 校验已冻结的 golden fixture
"$VENV/bin/python" crates/sync-protocol/interop/v2_interop.py verify

# 若需重新生成新的随机封装向量（会覆盖 v2.json，通常不要执行）
# "$VENV/bin/python" crates/sync-protocol/interop/v2_interop.py generate
```

如无 `uv`，也可使用 `python3 -m venv "$VENV" && PIP_CACHE_DIR="$TMPDIR/openless-interop-pip-cache" "$VENV/bin/pip" install -r crates/sync-protocol/interop/requirements.txt`。

## Rust 消费方式

Rust 侧读取 `v2.json` 后：

1. 对 `password` 调用 `NormalizedPassword::new(SecretInput::new(password))`（将 NFD `e\u{0301}` 规范化为 NFC `é`）。
2. 将 `snapshot` 反序列化为 `SnapshotUpload` 并调用 `derive_key(&normalized_pw, &snapshot.kdf)`。
3. 调用 `open(&snapshot, &snapshot.owner_github_id, &root_key)`，断言返回值等于 `plaintext.as_bytes()`。
