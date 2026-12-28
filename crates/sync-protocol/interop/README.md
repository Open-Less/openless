# Epsilon+ 互操作向量

[epsilon.json](epsilon.json) 只含虚构的固定测试输入和结果。Rust 验证所有字段，Node.js 使用独立的 OpenSSL 实现重新派生公钥、地址和本地口令密钥，并验证两份签名。两者都可以离线运行。

在仓库根目录执行以下命令。脚本已用 Node.js 26 和 OpenSSL 4.1.1 验证。

```sh
cargo test --offline --release -p openless-sync-protocol deterministic_interop_vector
node crates/sync-protocol/interop/verify.mjs
```

- 设备种子为连续字节 0 到 31。HKDF-SHA256 的 salt 是 UTF-8 的 `OL-EPS/1`，三个用途标签分别为 `X-Wing-06`、`Ed25519`、`ML-DSA-65`。X-Wing 公钥按 draft-06 排列。
- 二进制采用无填充 Base64url。公钥对象按 `kem,ed,ml` 顺序紧凑 JSON 编码，SHA-256 摘要即指纹。以原始指纹为输入，分别用 `vault` 和 `tip` 标签取 HKDF 输出的前 16 字节。
- AAD 的字段顺序为套件、保险库、相对文件名、角色、密钥代次、父摘要和附加约束。示例正文只用于验证签名字节。签名消息为 `[suite,"signed",H(aad),H(body)]` 的紧凑 UTF-8 JSON，其中 H 表示 SHA-256 后转 Base64url。先放 64 字节 Ed25519 签名，再放 3309 字节 ML-DSA-65 签名。
- 本地 Argon2id v19 向量使用测试口令 `test-passphrase`、16 个值为 5 的字节作盐、65536 KiB、3 轮、4 通道和 32 字节输出。该口令只用于本地设备密钥封装测试。

跨实现向量覆盖 X-Wing 公钥派生。随机封装、解封和 XChaCha20-Poly1305 的改动检测由 Rust 单元测试验证。
