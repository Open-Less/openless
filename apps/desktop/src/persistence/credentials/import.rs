use super::*;
use std::path::Path;

impl CredentialsVault {
    pub(crate) fn import_previous_installation(
        config: &openless_core::BackendConfig,
    ) -> Result<()> {
        #[cfg(target_os = "macos")]
        let source = config
            .home_dir
            .as_ref()
            .filter(|home| home.is_absolute() && home.parent().is_some())
            .context("Missing installation home")?
            .join(LEGACY_CREDS_DIR);
        #[cfg(windows)]
        let source = config.data_dir.clone();
        let path = source.join(LEGACY_CREDS_FILE);
        import_file(&path, |target| {
            CREDENTIAL_WORKER.run_sync(write_deadline(), move |request| {
                verify_destination(
                    target,
                    || {
                        invalidate_credentials_cache();
                        load_desktop_credentials_readonly_with(
                            |key| get_keyring_password(key, Some(request)),
                            cfg!(target_os = "macos"),
                        )
                    },
                    |root| save_credentials_on_worker(root, request),
                )
            })
        })
    }
}

fn import_file(path: &Path, import: impl FnOnce(CredsRoot) -> Result<()>) -> Result<()> {
    let Some((source, original)) = read_legacy_credentials_file_checked(path)? else {
        return Ok(());
    };
    let mut target = clean_credentials(&source);
    migrate_channels(&mut target);
    // A timed-out Keychain operation can still complete on its worker.
    // Only the caller that received verification can retire the source.
    import(target)?;
    let (_, current) =
        read_legacy_credentials_file_checked(path)?.context("Credential source disappeared")?;
    anyhow::ensure!(
        current == original,
        "Credential source changed during import"
    );
    std::fs::remove_file(path).context("Could not retire verified credential source")
}

fn verify_destination(
    mut target: CredsRoot,
    mut read: impl FnMut() -> Result<Option<CredsRoot>>,
    write: impl FnOnce(&CredsRoot) -> Result<()>,
) -> Result<()> {
    let persisted = match read()? {
        Some(existing) => existing,
        None => {
            write(&target)?;
            read()?.context("Credential import could not be verified")?
        }
    };
    // Only the destination owns the revision number. All payload fields must match.
    target.metadata_revision = persisted.metadata_revision;
    anyhow::ensure!(
        serde_json::to_value(&persisted)? == serde_json::to_value(&target)?,
        "Credential migration conflict"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn import_with(
        path: &Path,
        read: impl FnMut() -> Result<Option<CredsRoot>>,
        write: impl FnOnce(&CredsRoot) -> Result<()>,
    ) -> Result<()> {
        import_file(path, |target| verify_destination(target, read, write))
    }

    #[test]
    fn late_keychain_success_after_a_timeout_cannot_retire_the_only_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        let bytes = serde_json::to_vec(&CredsRoot::default()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let worker = CredentialWorker::new("delayed-test-vault");
        let (release, wait) = std::sync::mpsc::channel();
        let (verified, receipt) = std::sync::mpsc::channel();
        let result = import_file(&path, |target| {
            worker.run_sync(Instant::now() + Duration::from_secs(1), move |_request| {
                let existing = target.clone();
                let verified_target = verify_destination(
                    target,
                    || {
                        wait.recv_timeout(Duration::from_secs(5))?;
                        Ok(Some(existing.clone()))
                    },
                    |_| panic!("destination already matched"),
                );
                verified.send(verified_target.is_ok()).unwrap();
                verified_target
            })
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        release.send(()).unwrap();
        assert!(receipt.recv_timeout(Duration::from_secs(5)).unwrap());
        worker
            .run_sync(Instant::now() + Duration::from_secs(5), |_| Ok(()))
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn a_changed_plaintext_file_is_never_retired_by_an_earlier_import() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        let source = CredsRoot::default();
        std::fs::write(&path, serde_json::to_vec(&source).unwrap()).unwrap();
        let revised = serde_json::to_vec_pretty(&source).unwrap();
        let vault = RefCell::new(None);
        let result = import_with(
            &path,
            || Ok(vault.borrow().clone()),
            |value| {
                vault.replace(Some(value.clone()));
                std::fs::write(&path, &revised)?;
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), revised);
    }

    #[test]
    fn retain_source_on_write_failure_conflict_or_unverified_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        let mut source = CredsRoot::default();
        source.extra.insert("fixture".into(), true.into());
        let bytes = serde_json::to_vec(&source).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert!(import_with(&path, || Ok(None), |_| anyhow::bail!("denied")).is_err());
        assert!(import_with(
            &path,
            || Ok(Some(CredsRoot::default())),
            |_| panic!("must not overwrite")
        )
        .is_err());
        assert!(import_with(&path, || Ok(None), |_| Ok(())).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let vault = RefCell::new(None);
        import_with(
            &path,
            || Ok(vault.borrow().clone()),
            |value| {
                vault.replace(Some(value.clone()));
                Ok(())
            },
        )
        .unwrap();
        assert!(!path.exists());
        assert_eq!(vault.borrow().as_ref().unwrap().extra["fixture"], true);
        import_with(
            &path,
            || panic!("already imported"),
            |_| panic!("duplicate write"),
        )
        .unwrap();
    }
}
