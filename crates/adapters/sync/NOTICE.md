# OpenLess Epsilon+ source notice

The Rust production files under `sync-protocol/src` and `sync-client/src` come from
OpenLess at `refactor/l0-clean-slate`, commit
`d5d4b0bef29560e2f5c16237a4456e1214f33287`. The original GNU Affero General
Public License version 3 is included in [LICENSE](LICENSE), SHA-256
`8486a10c4393cee1c25392769ddd3b2d6c242d6ec7928e1414efff7dfb2f07ef`.

All 24 Rust files are byte-identical to their respective originals. The workspace
manifests and rustfmt configuration are new. Formatting uses the 2021 style edition
while both packages compile under the workspace Rust edition. The local ledger,
transport integration, command handling and behavior tests are new.

| Original directory | Git tree | SHA-256 of the sorted file manifest |
|---|---|---|
| `crates/sync-protocol/src` | `23a9aba91126810025c849dcaf8b6dad22c8a86e` | `1015fc707de7ca335a8e5f0cb7d67541b23a0006ba189ef07288acb053287724` |
| `crates/sync-client/src` | `5fa73e62734f852a6083f91796462372b6a6d449` | `61834696b518e9e9129e41af6e2c6ecfe7d7f059783ae59aff8ef9b88e34c1b7` |

Reproduce the manifest digest from each nested package directory with
`find src -name '*.rs' | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256`.
