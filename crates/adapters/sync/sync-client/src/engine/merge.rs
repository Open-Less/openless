use crate::Versions;
/// Missing base means no prior common value. An explicit None inside a set is a deletion.
pub fn merge_versions(base: Option<&Versions>, local: &Versions, remote: &Versions) -> Versions {
    if local == remote || base == Some(local) {
        remote.clone()
    } else if base == Some(remote) {
        local.clone()
    } else {
        local.union(remote).cloned().collect()
    }
}
