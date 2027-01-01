//! One-time cutover. Never open a store in Roaming, including on failure.
use anyhow::{ensure, Context, Result};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn directory_exists(path: &Path) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "Refusing reparse point {}",
            path.display()
        );
    }
    ensure!(meta.is_dir(), "Not a directory: {}", path.display());
    Ok(true)
}

fn migrate(
    roaming: &Path,
    data: &Path,
    config: &Path,
    move_directory: impl Fn(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let destination = data.parent().context("Missing installation directory")?;
    let old_data = roaming.join(crate::build_identity::DIRECTORY);
    let old_config = roaming.join(crate::build_identity::BUNDLE_ID);
    let mut moves = Vec::new();
    // Leave the database in place until the smaller pairing store is ready.
    for (source, target) in [(&old_config, config), (&old_data, data)] {
        if directory_exists(source)? {
            ensure!(
                !directory_exists(target)?,
                "Both {} and {} exist. Neither was overwritten.",
                source.display(),
                target.display()
            );
            moves.push((source, target));
        }
    }
    if moves.is_empty() {
        return Ok(());
    }
    if !directory_exists(destination)? {
        fs::create_dir(destination)?;
    }
    // A running older desktop owns this lease. Never move its open database.
    let _lease = match fs::OpenOptions::new()
        .write(true)
        .open(old_data.join("desktop.lock"))
    {
        Ok(file) => {
            file.try_lock()
                .context("Close the previous OpenLess before upgrading")?;
            Some(file)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let mut moved_config = false;
    for (source, target) in moves {
        if let Err(error) = move_directory(source, target) {
            let failure = error.context(format!(
                "Cannot move {} to {}. No merge or overwrite was attempted.",
                source.display(),
                target.display()
            ));
            // The destination can become occupied after preflight. Roll back
            // only our successful first move, with the same no-replace API.
            if moved_config {
                if let Err(undo) = move_directory(config, &old_config) {
                    return Err(failure.context(format!(
                        "The pairing store could not be returned from {} to {}: {undo:#}",
                        config.display(),
                        old_config.display()
                    )));
                }
            }
            return Err(failure);
        }
        moved_config = source == &old_config;
    }
    Ok(())
}

const MOVED: &str = ".roaming-cutover-v1";

fn completed(data: &Path) -> Result<bool> {
    if !directory_exists(data)? {
        return Ok(false);
    }
    match fs::symlink_metadata(data.join(MOVED)) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file() && metadata.len() == 0,
                "Invalid storage migration receipt"
            );
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(crate) struct Relocation {
    roaming: PathBuf,
    config: PathBuf,
}

impl Relocation {
    // A custom base gets an installation-specific suffix. Selecting Roaming
    // itself used to point to the same folder as the old default.
    fn relocated_base(&self, data: &Path, current: &str) -> Result<Option<String>> {
        let path = Path::new(current.trim());
        if path.as_os_str().is_empty() {
            return Ok(None);
        }
        let mut components = path.components();
        for prefix in self.roaming.components() {
            if !components
                .next()
                .is_some_and(|item| item.as_os_str().eq_ignore_ascii_case(prefix.as_os_str()))
            {
                return Ok(None);
            }
        }
        let Some(installation) = components.next() else {
            return Ok(Some(String::new()));
        };
        let installation = installation.as_os_str();
        let root = if installation.eq_ignore_ascii_case(crate::build_identity::DIRECTORY) {
            data
        } else if installation.eq_ignore_ascii_case(crate::build_identity::BUNDLE_ID) {
            &self.config
        } else {
            return Ok(None);
        };
        let suffix = components.as_path();
        ensure!(
            !suffix
                .components()
                .any(|p| p == std::path::Component::ParentDir),
            "Unexpected parent component in the previous models directory"
        );
        Ok(Some(
            root.join(suffix)
                .to_str()
                .context("Invalid models directory")?
                .to_owned(),
        ))
    }

    pub(crate) fn finish(
        self,
        data: &Path,
        current: String,
        recovery_pending: bool,
        persist: impl FnOnce(&str) -> Result<()>,
    ) -> Result<String> {
        let adjusted = self.relocated_base(data, &current)?;
        if !recovery_pending {
            if let Some(value) = &adjusted {
                persist(value)?;
            }
            // Created only after preferences commit. Recovery and a crash
            // before this point must be able to resume on the next launch.
            fs::File::create_new(data.join(MOVED)).context("Cannot record storage upgrade")?;
        }
        Ok(adjusted.unwrap_or(current))
    }
}

#[cfg(all(windows, not(test)))]
pub(crate) fn migrate_roaming(
    paths: &openless_core::desktop_paths::DesktopPaths,
) -> Result<Option<Relocation>> {
    use windows::{
        core::HSTRING,
        Win32::{Storage::FileSystem::MoveFileW, UI::Shell::FOLDERID_RoamingAppData},
    };
    if crate::build_identity::is_verification() || completed(&paths.data)? {
        return Ok(None);
    }
    let roaming = super::directories::known_folder(&FOLDERID_RoamingAppData)?;
    let config = super::config_dir()?;
    migrate(&roaming, &paths.data, &config, |source, target| {
        // MoveFileW refuses existing destinations and cross-volume directory moves.
        unsafe {
            MoveFileW(
                &HSTRING::from(source.as_os_str()),
                &HSTRING::from(target.as_os_str()),
            )?
        };
        Ok(())
    })?;
    Ok(Some(Relocation { roaming, config }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let roaming = root.path().join("Roaming");
        let source = roaming.join(crate::build_identity::DIRECTORY);
        let local = root.path().join("Local/OpenLess");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&local).unwrap();
        fs::write(source.join("history"), "original").unwrap();
        fs::write(local.join("log"), "unrelated").unwrap();
        (root, roaming, local.join("Data"), local.join("config"))
    }

    #[test]
    fn first_start_moves_whole_stores_and_second_start_does_nothing() {
        let (_root, roaming, data, config) = fixture();
        let old = roaming.join(crate::build_identity::BUNDLE_ID);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("pairings"), "paired").unwrap();
        migrate(&roaming, &data, &config, |src, dst| {
            Ok(fs::rename(src, dst)?)
        })
        .unwrap();
        migrate(&roaming, &data, &config, |_, _| panic!("already migrated")).unwrap();
        assert!(!roaming.join(crate::build_identity::DIRECTORY).exists());
        assert!(!old.exists());
        assert_eq!(fs::read(data.join("history")).unwrap(), b"original");
        assert_eq!(fs::read(config.join("pairings")).unwrap(), b"paired");
        assert_eq!(
            fs::read(data.parent().unwrap().join("log")).unwrap(),
            b"unrelated"
        );
    }

    #[test]
    fn moved_models_are_reachable_and_the_old_store_is_not_recreated() {
        let (root, roaming, data, config) = fixture();
        let old = roaming.join(crate::build_identity::DIRECTORY);
        let user = root.path().join("External");
        let nested = old.join("Personal");
        for base in [&roaming, &nested, &user] {
            let models = base.join(crate::build_identity::DIRECTORY).join("models");
            fs::create_dir_all(&models).unwrap();
            fs::write(models.join("weights"), b"model").unwrap();
        }
        migrate(&roaming, &data, &config, |src, dst| {
            Ok(fs::rename(src, dst)?)
        })
        .unwrap();
        let upgrade = || Relocation {
            roaming: roaming.clone(),
            config: config.clone(),
        };
        for (base, new) in [
            (&roaming, PathBuf::new()),
            (&nested, data.join("Personal")),
            (&user, user.clone()),
        ] {
            let mapped = upgrade()
                .finish(&data, base.to_str().unwrap().into(), true, |_| {
                    panic!("cannot commit during recovery")
                })
                .unwrap();
            assert_eq!(mapped, new.to_str().unwrap());
            let root = if mapped.is_empty() {
                data.clone()
            } else {
                Path::new(&mapped).join(crate::build_identity::DIRECTORY)
            };
            assert_eq!(fs::read(root.join("models/weights")).unwrap(), b"model");
            assert!(!completed(&data).unwrap());
        }
        assert!(upgrade()
            .finish(
                &data,
                roaming.to_str().unwrap().into(),
                false,
                |_| anyhow::bail!("preferences unavailable")
            )
            .is_err());
        assert!(!completed(&data).unwrap());
        let old_path = roaming.to_str().unwrap().to_ascii_uppercase();
        let mapped = upgrade()
            .finish(&data, old_path, false, |base| {
                assert!(base.is_empty());
                Ok(())
            })
            .unwrap();
        assert_eq!(mapped, "");
        assert!(completed(&data).unwrap());
        assert!(!old.exists());
    }

    #[test]
    fn a_late_database_conflict_rolls_back_pairings_without_replacing_anything() {
        for recreated in [false, true] {
            let (_root, roaming, data, config) = fixture();
            let original = roaming.join(crate::build_identity::DIRECTORY);
            let pairings = roaming.join(crate::build_identity::BUNDLE_ID);
            fs::create_dir(&pairings).unwrap();
            fs::write(pairings.join("pairings"), "paired").unwrap();
            let calls = std::cell::Cell::new(0);
            let failure = migrate(&roaming, &data, &config, |src, dst| {
                calls.set(calls.get() + 1);
                if src == original {
                    fs::create_dir(&data)?;
                    fs::write(data.join("history"), "other")?;
                    if recreated {
                        fs::create_dir(&pairings)?;
                        fs::write(pairings.join("pairings"), "new")?;
                    }
                }
                if dst.try_exists()? {
                    return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
                }
                Ok(fs::rename(src, dst)?)
            })
            .unwrap_err();
            assert_eq!(calls.get(), 3);
            assert_eq!(fs::read(original.join("history")).unwrap(), b"original");
            assert_eq!(fs::read(data.join("history")).unwrap(), b"other");
            assert!(!completed(&data).unwrap());
            if recreated {
                assert!(format!("{failure:#}").contains("could not be returned"));
                assert_eq!(fs::read(pairings.join("pairings")).unwrap(), b"new");
                assert_eq!(fs::read(config.join("pairings")).unwrap(), b"paired");
            } else {
                assert_eq!(fs::read(pairings.join("pairings")).unwrap(), b"paired");
                assert!(!config.exists());
            }
        }
    }

    #[test]
    fn conflict_busy_and_cross_device_leave_originals_intact() {
        let (_root, roaming, data, config) = fixture();
        let old = roaming.join(crate::build_identity::DIRECTORY);
        let lock = fs::File::create(old.join("desktop.lock")).unwrap();
        lock.lock().unwrap();
        assert!(migrate(&roaming, &data, &config, |_, _| panic!("in use")).is_err());
        drop(lock);
        assert!(
            migrate(&roaming, &data, &config, |_, _| Err(io::Error::from(
                io::ErrorKind::CrossesDevices
            )
            .into()))
            .is_err()
        );
        assert!(!data.exists());
        fs::create_dir(&data).unwrap();
        fs::write(data.join("history"), "new").unwrap();
        assert!(migrate(&roaming, &data, &config, |_, _| panic!("conflict")).is_err());
        assert_eq!(fs::read(old.join("history")).unwrap(), b"original");
        assert_eq!(fs::read(data.join("history")).unwrap(), b"new");
    }
}
