use UpdateError::*;
use openless_domain_lifecycle::{ReleasePolicy, UPDATE_ARCHIVE_LIMIT};
use openless_lifecycle_contract::*;
use openless_values::{BoxFuture, LocationId};
use std::{
    fs::File,
    io::{Read, Seek},
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::io::{AsyncWrite, AsyncWriteExt, BufWriter};

const PUBLIC_KEY: &str = include_str!("../../../../shared/updater.pub");
type Install = Arc<dyn Fn(File) -> bool + Send + Sync>;

pub struct Updates {
    installed: String,
    target: (&'static str, &'static str),
    isolated: bool,
    candidate: Mutex<Option<(LocationId, String)>>,
    install: Option<Install>,
}

impl Updates {
    pub fn new(
        version: &str,
        isolated: bool,
        target: (&'static str, &'static str),
        install: impl Fn(File) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            install: Some(Arc::new(install)),
            ..Self::manual(version, isolated, target)
        }
    }

    /// Hosts without a native signed installer can still check release metadata.
    pub fn manual(version: &str, isolated: bool, target: (&'static str, &'static str)) -> Self {
        Self {
            installed: version.into(),
            target,
            isolated,
            candidate: Mutex::new(None),
            install: None,
        }
    }

    pub fn policy(&self) -> Result<ReleasePolicy, UpdateError> {
        let (platform, suffix) = self.target;
        let build = format!(
            "OpenLess-gpui-{platform}-{}{suffix}",
            std::env::consts::ARCH
        );
        let default = DesktopSettings::default().effective_update_channel(&self.installed);
        ReleasePolicy::new(&self.installed, default, &build, PUBLIC_KEY)
    }

    async fn get(
        &self,
        url: &str,
        max: usize,
        seconds: u64,
        output: &mut (impl AsyncWrite + Unpin),
    ) -> Result<(), UpdateError> {
        if self.isolated {
            return Err(Offline);
        }
        let mut response = reqwest::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(seconds))
            .build()
            .map_err(|_| Offline)?
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| Offline)?;
        let mut remaining = max;
        while let Some(chunk) = response.chunk().await.map_err(|_| Offline)? {
            remaining = remaining.checked_sub(chunk.len()).ok_or(Incompatible)?;
            output.write_all(&chunk).await.map_err(|_| InstallFailed)?;
        }
        output.flush().await.map_err(|_| InstallFailed)
    }
}

impl UpdateSource for Updates {
    fn latest(
        &self,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<Option<SignedUpdate>, UpdateError>> {
        Box::pin(async move {
            let (feed, suffix) = match channel {
                UpdateChannel::Stable => ("stable", ""),
                UpdateChannel::Beta => ("beta", "-beta"),
            };
            let url = format!(
                "https://dl.aeoform.com/updates/{feed}/latest-{}-{}{suffix}.json",
                self.target.0,
                std::env::consts::ARCH
            );
            let mut manifest = Vec::new();
            self.get(&url, 1024 * 1024, 12, &mut manifest).await?;
            let policy = self.policy()?.for_channel(channel);
            let release = policy.parse(&manifest)?;
            let mut slot = self.candidate.lock().map_err(|_| Offline)?;
            *slot = None;
            Ok(release.map(|release| {
                let id = LocationId(rand::random());
                *slot = Some((id, release.url().to_owned()));
                release.bind(id)
            }))
        })
    }
}

impl UpdateInstaller for Updates {
    fn verify_and_install(
        &self,
        update: SignedUpdate,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<(), UpdateError>> {
        Box::pin(async move {
            let install = self.install.clone().ok_or(Incompatible)?;
            let url = self
                .candidate
                .lock()
                .map_err(|_| InstallFailed)?
                .as_ref()
                .filter(|(id, _)| *id == update.artifact)
                .map(|(_, url)| url.clone())
                .ok_or(Incompatible)?;
            let file = tempfile::tempfile().map_err(|_| InstallFailed)?;
            let mut writer = BufWriter::with_capacity(128 * 1024, tokio::fs::File::from_std(file));
            self.get(&url, UPDATE_ARCHIVE_LIMIT, 300, &mut writer)
                .await?;
            let file = writer.into_inner().into_std().await;
            let policy = self.policy()?.for_channel(channel);
            // A newer check may have superseded this download. Claim only the
            // matching completed artifact, once, before invoking native code.
            self.candidate
                .lock()
                .map_err(|_| InstallFailed)?
                .take_if(|(id, _)| *id == update.artifact)
                .ok_or(Incompatible)?;
            tokio::task::spawn_blocking(move || install_signed(&policy, &update, file, &*install))
                .await
                .map_err(|_| InstallFailed)?
        })
    }
}

fn install_signed(
    policy: &ReleasePolicy,
    update: &SignedUpdate,
    mut file: File,
    install: &dyn Fn(File) -> bool,
) -> Result<(), UpdateError> {
    file.sync_all().map_err(|_| InstallFailed)?;
    file.rewind().map_err(|_| InstallFailed)?;
    let chunks = std::iter::from_fn(|| {
        let mut bytes = vec![0; 128 * 1024];
        match file.read(&mut bytes) {
            Ok(0) => None,
            Ok(n) => {
                bytes.truncate(n);
                Some(Ok(bytes))
            }
            Err(_) => Some(Err(InstallFailed)),
        }
    });
    policy.verify_chunks(update, chunks)?;
    file.rewind().map_err(|_| InstallFailed)?;
    install(file).then_some(()).ok_or(InstallFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use minisign::{KeyPair, sign};

    #[tokio::test]
    async fn signed_update_retains_the_candidate_when_the_download_is_offline() {
        let updates = Updates::new("1.0.0", true, ("example", ".zip"), |_| panic!("offline"));
        *updates.candidate.lock().unwrap() =
            Some((LocationId(4), "https://example.invalid/".into()));
        let update = || SignedUpdate {
            artifact: LocationId(4),
            version: "1.1.0".into(),
            signature: vec![],
        };
        for _ in 0..2 {
            assert_eq!(
                updates
                    .verify_and_install(update(), UpdateChannel::Stable)
                    .await,
                Err(Offline)
            );
        }
    }

    #[test]
    fn native_installer_only_receives_the_exact_signed_artifact() {
        let keys = KeyPair::generate_unencrypted_keypair().unwrap();
        let key = STANDARD.encode(keys.pk.to_box().unwrap().to_string());
        let policy = ReleasePolicy::new("1.0.0", UpdateChannel::Stable, "Example", &key).unwrap();
        let bytes = vec![42; 300 * 1024];
        let signature = sign(
            Some(&keys.pk),
            &keys.sk,
            bytes.as_slice(),
            Some("file:Example\tversion:1.1.0"),
            None,
        )
        .unwrap();
        let update = SignedUpdate {
            artifact: LocationId(4),
            version: "1.1.0".into(),
            signature: signature.to_string().into_bytes(),
        };
        let download = |data: &[u8]| {
            let mut file = tempfile::tempfile().unwrap();
            std::io::Write::write_all(&mut file, data).unwrap();
            file
        };
        assert_eq!(
            install_signed(&policy, &update, download(b"changed"), &|_| panic!(
                "must not run"
            )),
            Err(InvalidSignature)
        );
        install_signed(&policy, &update, download(&bytes), &|mut file| {
            let mut actual = Vec::new();
            file.read_to_end(&mut actual).unwrap();
            actual == bytes
        })
        .unwrap();
    }
}
