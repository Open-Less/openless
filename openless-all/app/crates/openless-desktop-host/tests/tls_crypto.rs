use openless_desktop_host::remote_server::tls_crypto::install_tls_crypto_provider;
#[test]
#[allow(deprecated)]
fn tls_provider_install_allows_client_config() {
    install_tls_crypto_provider();
    install_tls_crypto_provider();
    let _ = rustls::ClientConfig::builder()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
}
