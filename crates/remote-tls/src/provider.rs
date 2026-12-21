// The desktop workspace intentionally pins `ring` rather than C/CMake `aws-lc-sys`.
#[allow(deprecated)]
pub(crate) fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub fn install_tls_crypto_provider() {
    let _ = ring_provider().install_default();
}
