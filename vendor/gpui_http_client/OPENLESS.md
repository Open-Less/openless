# GPUI HTTP client for OpenLess

The [published gpui_http_client 0.2.2 archive](https://static.crates.io/crates/gpui_http_client/gpui_http_client-0.2.2.crate)
supplies the Rust sources, normalized manifest and Apache-2.0 license. The published
archive marks its Git checkout dirty. The archive digest in the source lock pins the
exact release. The audited digest covers these files before the manifest edit and
this note. The nested lockfile and Cargo packaging metadata are omitted.

The only dependency change disables the default `xattr` feature of
`zed-async-tar 0.5.0-zed`. The client calls `Archive::new(...).unpack(...)`
without enabling extended-attribute restoration. The optional dependency
`xattr 0.2.3` references a removed Linux `libc::ENOATTR` constant. Other archive
clients keep their own feature selections. Remove this override when upgrading
to a release that no longer pulls in the incompatible dependency.
