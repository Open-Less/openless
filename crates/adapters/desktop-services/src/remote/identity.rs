use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use openless_credentials_contract::{CredentialError, ItemKey, ProtectedValue};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose,
};
use sha2::{Digest, Sha256};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};
use zeroize::Zeroizing;

pub(super) struct Tls {
    pub acceptor: TlsAcceptor,
    pub certificate: Vec<u8>,
    pub fingerprint: String,
}

pub(super) async fn prepare(
    identity: Option<&Identity>,
    ips: &[Ipv4Addr],
) -> Result<Tls, RemoteError> {
    let failure = |_| AuthenticationUnavailable;
    let mut ca = CertificateParams::default();
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca.distinguished_name = DistinguishedName::new();
    ca.distinguished_name
        .push(DnType::CommonName, "OpenLess Remote Input");
    let saved = if let Some((items, namespace)) = identity {
        let key = ItemKey {
            namespace: namespace.clone(),
            account: "remote-tls-authority-v1".into(),
        };
        match items.read(key).await {
            Ok(value) => Some(Zeroizing::new(value.0)),
            Err(CredentialError::Missing) => None,
            Err(_) => return Err(AuthenticationUnavailable),
        }
    } else {
        None
    };
    let (key, certificate) = match saved {
        Some(bytes) => {
            let (secret, public): (String, String) =
                serde_json::from_slice(&bytes).map_err(|_| AuthenticationUnavailable)?;
            let secret = Zeroizing::new(secret);
            let der = Zeroizing::new(
                STANDARD
                    .decode(secret.as_bytes())
                    .map_err(|_| AuthenticationUnavailable)?,
            );
            let key = KeyPair::try_from(der.as_slice()).map_err(failure)?;
            (
                key,
                STANDARD
                    .decode(public)
                    .map_err(|_| AuthenticationUnavailable)?,
            )
        }
        None => {
            let key = KeyPair::generate().map_err(failure)?;
            let certificate = ca.self_signed(&key).map_err(failure)?.der().to_vec();
            if let Some((items, namespace)) = identity {
                let id = ItemKey {
                    namespace: namespace.clone(),
                    account: "remote-tls-authority-v1".into(),
                };
                let secret = Zeroizing::new(STANDARD.encode(key.serialize_der()));
                let data = serde_json::to_vec(&(secret.as_str(), STANDARD.encode(&certificate)))
                    .map_err(|_| AuthenticationUnavailable)?;
                items
                    .write(id, ProtectedValue(data.into_boxed_slice()))
                    .await
                    .map_err(|_| AuthenticationUnavailable)?;
            }
            (key, certificate)
        }
    };
    let issuer = Issuer::from_ca_cert_der(&certificate.as_slice().into(), key).map_err(failure)?;
    let mut params =
        CertificateParams::new(ips.iter().map(ToString::to_string).collect::<Vec<_>>())
            .map_err(failure)?;
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::hours(1);
    params.not_after = now + time::Duration::days(90);
    let leaf = KeyPair::generate().map_err(failure)?;
    let cert = params.signed_by(&leaf, &issuer).map_err(failure)?;
    // Match the workspace's existing rustls provider, including its client TLS stack.
    #[allow(deprecated)]
    let server = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| AuthenticationUnavailable)?
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.der().clone()],
        PrivatePkcs8KeyDer::from(leaf.serialize_der()).into(),
    )
    .map_err(|_| AuthenticationUnavailable)?;
    let fingerprint = format!("{:X}", Sha256::digest(&certificate));
    Ok(Tls {
        acceptor: TlsAcceptor::from(Arc::new(server)),
        certificate,
        fingerprint,
    })
}
