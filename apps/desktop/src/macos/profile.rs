use super::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::RwLock};

pub(super) struct Profile {
    pub data: PathBuf,
    pub legacy: PathBuf,
    pub cache: PathBuf,
    pub identity: String,
    pub isolated: bool,
    pub defaults: os::Defaults,
    pub locations: Arc<RwLock<BTreeMap<u64, PathBuf>>>,
}
impl Profile {
    pub fn resolve() -> Result<Self> {
        let (dirs, identity, isolated) = match std::env::var_os("OPENLESS_PROFILE") {
            None => (
                os::Directories::current().map_err(|_| "home directory")?,
                os::BUNDLE_ID.to_owned(),
                false,
            ),
            Some(home) => {
                let home = PathBuf::from(home);
                if !home.is_absolute() || !home.is_dir() {
                    return Err("invalid isolated profile");
                }
                let home = home
                    .canonicalize()
                    .map_err(|_| "invalid isolated profile")?;
                let normal = os::Directories::current().map_err(|_| "native home")?;
                let proposed = os::Directories::under(&home);
                if normal.resolve(LocationId(1)) == proposed.resolve(LocationId(1))
                    || home.parent().is_none()
                {
                    return Err("isolated profile overlaps native home");
                }
                for path in [
                    "Library",
                    "Library/Application Support",
                    "Library/Application Support/OpenLess",
                    "Library/Application Support/com.openless.app",
                    "Library/Logs",
                    "Library/Caches",
                ] {
                    if home.join(path).is_symlink() {
                        return Err("redirected isolated profile");
                    }
                }
                os::isolate().map_err(|_| "profile isolation")?;
                let digest = Sha256::digest(home.as_os_str().as_encoded_bytes());
                (
                    os::Directories::under(&home),
                    format!("com.openless.isolated.{digest:x}"),
                    true,
                )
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
        let defaults = os::Defaults::suite(&identity).map_err(|_| "native preferences")?;
        let mut locations: BTreeMap<u64, PathBuf> = match defaults
            .read("ApprovedLocations")
            .map_err(|_| "native preferences")?
        {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| "approved directories")?,
            None => BTreeMap::new(),
        };
        locations.insert(1, data.join("models"));
        let legacy = data.with_file_name("OpenLess");
        Ok(Self {
            legacy,
            data,
            cache,
            identity,
            isolated,
            defaults,
            locations: Arc::new(RwLock::new(locations)),
        })
    }
    pub fn roots(&self) -> Vec<(LocationId, PathBuf)> {
        self.locations
            .read()
            .unwrap()
            .iter()
            .map(|(&id, path)| (LocationId(id), path.clone()))
            .collect()
    }
    pub fn grant(&self, path: PathBuf) -> Result<LocationId> {
        let mut approved = self.locations.write().map_err(|_| "directory registry")?;
        if let Some((&id, _)) = approved.iter().find(|(_, p)| **p == path) {
            return Ok(LocationId(id));
        }
        let id = approved
            .keys()
            .last()
            .copied()
            .unwrap_or(1)
            .checked_add(1)
            .ok_or("location overflow")?;
        let mut next = approved.clone();
        next.insert(id, path);
        let bytes = serde_json::to_vec(&next).map_err(|_| "directory encoding")?;
        self.defaults
            .write("ApprovedLocations", Some(&bytes))
            .map_err(|_| "directory preference")?;
        *approved = next;
        Ok(LocationId(id))
    }
    pub fn location(&self, id: LocationId) -> Option<PathBuf> {
        self.locations.read().ok()?.get(&id.0).cloned()
    }
}
