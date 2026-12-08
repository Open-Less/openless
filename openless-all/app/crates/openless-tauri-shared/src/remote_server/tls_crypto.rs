pub fn install_tls_crypto_provider() {
    // Select the process provider before creating the first HTTP or WebSocket client.
    let _ = rustls::crypto::ring::default_provider().install_default();
}
