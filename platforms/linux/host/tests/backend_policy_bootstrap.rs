use openless_core::{
    platform_policy,
    testing::{FixtureTextPolisher, FixtureTranscriptionEngine},
    BackendConfig, BackendErrorCode,
};
use openless_host_profiles::platform_policy::HostPlatformPolicy;
use openless_linux_host::LinuxBackendBuilder;
use std::sync::Arc;

#[tokio::test]
async fn both_linux_builder_paths_report_policy_conflicts_before_opening_stores() {
    assert!(platform_policy::install(Arc::new(HostPlatformPolicy)).is_ok());

    let data_dir = std::env::temp_dir().join(format!(
        "openless-linux-policy-conflict-{}",
        uuid::Uuid::new_v4()
    ));
    let config = BackendConfig {
        data_dir: data_dir.clone(),
        ..Default::default()
    };

    let shared = LinuxBackendBuilder::from_shared_providers(config.clone())
        .err()
        .expect("the shared-providers entry point must report the conflict");
    assert_eq!(shared.code, BackendErrorCode::InvalidState);
    assert!(!data_dir.exists());

    let explicit = LinuxBackendBuilder::new(
        config,
        Arc::new(FixtureTranscriptionEngine::successful("fixture", 1)),
        Arc::new(FixtureTextPolisher::successful("fixture")),
    )
    .build()
    .err()
    .expect("the explicit-providers entry point must report the conflict");
    assert_eq!(explicit, shared);
    assert!(!data_dir.exists());
}
