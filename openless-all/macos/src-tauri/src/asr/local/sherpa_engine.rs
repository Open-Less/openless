#![allow(dead_code, unused_imports)]
pub(crate) use openless_sherpa_engine::{cancel, listen, native, status, Phase, Status};

pub(crate) async fn prepare() -> anyhow::Result<()> {
    prepare_in(crate::persistence::data_dir()?, true).await
}

pub(crate) async fn prepare_in(
    data_dir: std::path::PathBuf,
    allow_download: bool,
) -> anyhow::Result<()> {
    openless_sherpa_engine::prepare_in_with_client(
        data_dir,
        allow_download,
        crate::polish::http_client_builder,
    )
    .await
}

pub(crate) async fn remove() -> anyhow::Result<()> {
    openless_sherpa_engine::remove_in(crate::persistence::data_dir()?).await
}
