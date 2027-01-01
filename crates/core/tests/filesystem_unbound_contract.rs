//! A separate integration binary keeps this pre-install assertion independent
//! of every test that installs the process-wide host adapter.

#[test]
fn unbound_filesystem_never_silently_uses_the_host() {
    let error = openless_core::fs_ops::metadata(std::env::temp_dir()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotConnected);
}
