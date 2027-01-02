use UpdateError::*;
use openless_domain_lifecycle::ReleasePolicy;
use openless_lifecycle_contract::*;
use openless_values::{BoxFuture, LocationId};
use std::{
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const PUBLIC_KEY: &str = include_str!("../../../../shared/updater.pub");
type Install = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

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
        install: impl Fn(&Path) -> bool + Send + Sync + 'static,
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

    async fn get(&self, url: &str, max: usize, seconds: u64) -> Result<Vec<u8>, UpdateError> {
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
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Offline)? {
            if chunk.len() > max - data.len() {
                return Err(Incompatible);
            }
            data.extend_from_slice(&chunk);
        }
        Ok(data)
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
            let manifest = self.get(&url, 1024 * 1024, 12).await?;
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
            let (_, url) = self
                .candidate
                .lock()
                .map_err(|_| InstallFailed)?
                .take()
                .filter(|(id, _)| *id == update.artifact)
                .ok_or(Incompatible)?;
            let bytes = self.get(&url, 768 * 1024 * 1024, 300).await?;
            let policy = self.policy()?.for_channel(channel);
            tokio::task::spawn_blocking(move || install_signed(&policy, &update, &bytes, &*install))
                .await
                .map_err(|_| InstallFailed)?
        })
    }
}

fn install_signed(
    policy: &ReleasePolicy,
    update: &SignedUpdate,
    bytes: &[u8],
    install: &dyn Fn(&Path) -> bool,
) -> Result<(), UpdateError> {
    policy.verify(update, [bytes])?;
    let mut file = tempfile::NamedTempFile::new().map_err(|_| InstallFailed)?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| InstallFailed)?;
    install(file.path()).then_some(()).ok_or(InstallFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use minisign::{KeyPair, sign};

    #[test]
    fn native_installer_only_receives_the_exact_signed_artifact() {
        let keys = KeyPair::generate_unencrypted_keypair().unwrap();
        let key = STANDARD.encode(keys.pk.to_box().unwrap().to_string());
        let policy = ReleasePolicy::new("1.0.0", UpdateChannel::Stable, "Example", &key).unwrap();
        let bytes = b"isolated synthetic installer";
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
        assert_eq!(
            install_signed(&policy, &update, b"changed", &|_| panic!("must not run")),
            Err(InvalidSignature)
        );
        install_signed(&policy, &update, bytes, &|path| {
            std::fs::read(path).unwrap() == bytes
        })
        .unwrap();
    }
}
