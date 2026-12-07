//! Real loopback TLS/axum adapter fixture; OS microphone and desktop ASR remain fixtures.
use axum::{
    extract::{State, WebSocketUpgrade},
    routing::get,
    Router,
};
use openless_core::RemoteInputApi;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::sync::Arc;
#[path = "../../../../shared/remote_tls/native_ws.rs"]
mod native_ws;
#[derive(Clone)]
struct NativeState {
    remote: Arc<dyn RemoteInputApi>,
    shutdown: tokio::sync::watch::Sender<bool>,
}
async fn upgrade(
    State(state): State<NativeState>,
    axum::Extension(binding): axum::Extension<native_ws::NativeTlsBinding>,
    ws: WebSocketUpgrade,
) -> impl axum::response::IntoResponse {
    ws.max_message_size(65564)
        .max_frame_size(65564)
        .on_upgrade(move |socket| {
            native_ws::serve(
                socket,
                state.remote,
                "127.0.0.1".into(),
                binding,
                state.shutdown.subscribe(),
            )
        })
}
pub struct NativeTlsFixture {
    pub endpoint: String,
    pub cert_sha256: String,
    shutdown: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}
impl NativeTlsFixture {
    pub fn disconnect_clients(&self) {
        self.shutdown.send_replace(true);
    }
    pub fn permit_reconnect(&self) {
        self.shutdown.send_replace(false);
    }
    pub async fn new(remote: Arc<dyn RemoteInputApi>) -> Self {
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::default();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign];
        let ca = params.self_signed(&ca_key).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let issuer = rcgen::Issuer::new(params, ca_key);
        let cert = rcgen::CertificateParams::new(vec!["127.0.0.1".into()])
            .unwrap()
            .signed_by(&key, &issuer)
            .unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
        let ca_der = ca.der().to_vec();
        let cert_sha256 = hex::encode(Sha256::digest(&ca_der));
        let (shutdown, _receiver) = tokio::sync::watch::channel(false);
        let router = Router::new()
            .route("/native/v1", get(upgrade))
            .route(
                "/cert.cer",
                get(move || {
                    let ca = ca_der.clone();
                    async move { ca }
                }),
            )
            .with_state(NativeState {
                remote,
                shutdown: shutdown.clone(),
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let task = tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let router = router.clone();
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let binding = tls
                        .get_ref()
                        .1
                        .export_keying_material(
                            [0u8; 32],
                            openless_core::remote_native::NATIVE_TLS_EXPORTER,
                            None,
                        )
                        .unwrap();
                    let service = hyper_util::service::TowerToHyperService::new(
                        router.layer(axum::Extension(native_ws::NativeTlsBinding(binding))),
                    );
                    let _ = hyper_util::server::conn::auto::Builder::new(
                        hyper_util::rt::TokioExecutor::new(),
                    )
                    .serve_connection_with_upgrades(hyper_util::rt::TokioIo::new(tls), service)
                    .await;
                });
            }
        });
        Self {
            endpoint,
            cert_sha256,
            shutdown,
            task,
        }
    }
}
impl Drop for NativeTlsFixture {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        self.task.abort();
    }
}
