use super::*;
use sha2::{Digest, Sha256};

pub struct Profile {
    pub data: PathBuf,
    pub legacy: PathBuf,
    pub legacy_credentials: Option<PathBuf>,
    pub cache: PathBuf,
    pub identity: String,
    pub isolated: bool,
}

impl Profile {
    pub fn resolve() -> Result<Self> {
        let native = os::Directories::current().map_err(|_| "home directory")?;
        let (dirs, identity, isolated) = match std::env::var_os("OPENLESS_PROFILE") {
            None => (native, os::BUNDLE_ID.to_owned(), false),
            Some(home) => {
                let home = PathBuf::from(home);
                if !home.is_absolute() || !home.is_dir() {
                    return Err("invalid isolated profile");
                }
                let home = home
                    .canonicalize()
                    .map_err(|_| "invalid isolated profile")?;
                let dirs = os::directories(&home);
                if home.parent().is_none()
                    || native.resolve(LocationId(1)) == dirs.resolve(LocationId(1))
                {
                    return Err("isolated profile overlaps native home");
                }
                for id in 1..=4 {
                    let path = dirs.resolve(LocationId(id)).ok_or("platform path")?;
                    if !path.starts_with(&home)
                        || path
                            .ancestors()
                            .take_while(|p| *p != home)
                            .any(Path::is_symlink)
                    {
                        return Err("redirected isolated profile");
                    }
                }
                #[cfg(target_os = "macos")]
                os::isolate().map_err(|_| "profile isolation")?;
                let digest = Sha256::digest(home.as_os_str().as_encoded_bytes());
                (dirs, format!("com.openless.isolated.{digest:x}"), true)
            }
        };
        let location = |dir| {
            let id = futures::executor::block_on(dirs.locate(dir))
                .map_err(|_| "platform directories")?;
            dirs.resolve(id).map(Path::to_owned).ok_or("platform path")
        };
        let data = location(Directory::ApplicationData)?;
        let cache = location(Directory::Cache)?;
        location(Directory::Logs)?;
        let legacy = os::legacy(&dirs, &data)?;
        if isolated && legacy.is_symlink() {
            return Err("redirected isolated profile");
        }
        Ok(Self {
            data,
            legacy,
            #[cfg(target_os = "macos")]
            legacy_credentials: (!isolated).then(|| dirs.legacy_credentials().to_owned()),
            #[cfg(not(target_os = "macos"))]
            legacy_credentials: None,
            cache,
            identity,
            isolated,
        })
    }

    pub fn directories(
        &self,
        storage: &openless_adapter_storage::Storage,
    ) -> Result<Arc<ApprovedDirectories>> {
        storage
            .directories(self.data.join("models"), |key| {
                os::preferences(&self.identity, key)
            })
            .map(Arc::new)
            .map_err(|_| "approved directories")
    }
}
