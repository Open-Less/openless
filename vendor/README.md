# Desktop source pins

The [source lock](sources.lock.json) records the Apache-2.0 imports of CPAL and GPUI
from `8bc4fc4707d8b30d0b330646cbfd5ad22107921f` and the published GPUI HTTP
client. All three patch overrides are outside the OpenLess workspace.
Keep their license files with the source distributions.

* [CPAL 0.18.2](cpal/OPENLESS_PATCH.md) retains passive Linux monitor capture,
  input-loss handling and apartment-local WASAPI devices with packet release guards.
  Its tree matches the audited import.
* [GPUI 0.2.2](gpui/OPENLESS.md) retains native overlay, lifecycle, CJK layout
  and rendering changes. The benchmark dispatch API is crate-private. The
  macOS text-input callback now preserves key-repeat information. The lock
  records both the audited import and the current tree.
* [GPUI HTTP client 0.2.2](gpui_http_client/OPENLESS.md) uses the published Rust
  sources and disables the unused legacy xattr dependency of its tar reader.

To reproduce a tree digest, map each relative POSIX file name in its package
to the lowercase SHA-256 of its bytes. Hash the UTF-8 encoding of that JSON object
with sorted keys and no whitespace. Exclude build output, Git metadata and
`.DS_Store`. The archive hashes identify the upstream releases recorded by the
audit. Local verification compares the Git blobs and license notices.
