#![cfg(target_os = "macos")]
use openless_lifecycle_contract::{
    CliIntent, Directory, DirectoryLayout, InstanceControl, InstanceRole,
};
use openless_os_macos::{Directories, Instance};
use std::process::Command;

#[tokio::test]
async fn secondary_forwards_to_live_primary_before_loading_services() {
    let home = tempfile::tempdir().unwrap();
    let dirs = Directories::under(home.path());
    let data = dirs.locate(Directory::ApplicationData).await.unwrap();
    let owner = Instance::under(dirs.resolve(data).unwrap());
    assert_eq!(
        owner.claim_or_forward(CliIntent::ShowMain).await.unwrap(),
        InstanceRole::Primary
    );
    let mut intents = owner.forwarded();
    let result = Command::new(env!("CARGO_BIN_EXE_openless-desktop"))
        .env("OPENLESS_PROFILE", home.path())
        .arg("--open-settings")
        .status()
        .unwrap();
    assert!(result.success());
    let forwarded = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        std::future::poll_fn(|cx| intents.as_mut().poll_next(cx)),
    )
    .await
    .expect("secondary did not forward");
    assert_eq!(forwarded, Some(Ok(CliIntent::OpenSettings)));
}
