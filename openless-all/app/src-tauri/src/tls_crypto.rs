pub(crate) fn install_tls_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}
