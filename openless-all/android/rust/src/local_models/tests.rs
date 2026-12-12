use super::*;

#[test]
fn repository_models_never_advertise_or_accept_github_release_mirrors() {
    let catalog = ModelCatalog::standard();
    let sensevoice = LocalAsrTarget::parse(SHERPA, "sense-voice-small-zh").unwrap();
    let sources = supported_mirrors(&catalog, &sensevoice);
    assert!(sources.contains(&LocalAsrMirror::Huggingface));
    assert!(!sources.contains(&LocalAsrMirror::GithubRelease));
    assert!(download_mirror(&catalog, &sensevoice, Some(LocalAsrMirror::GithubRelease), "huggingface").is_err());
    assert_eq!(download_mirror(&catalog, &sensevoice, None, "github-release").unwrap(), Some(LocalAsrMirror::Huggingface));
    assert_eq!(download_mirror(&catalog, &sensevoice, Some(LocalAsrMirror::HfMirror), "github-release").unwrap(), Some(LocalAsrMirror::HfMirror));
}

#[test]
fn every_sherpa_catalog_entry_advertises_only_its_real_transport_sources() {
    let catalog = ModelCatalog::standard();
    let mut repositories = 0;
    let mut archives = 0;
    for entry in catalog.entries().iter().filter(|e| e.target.runtime == SHERPA) {
        let sources = supported_mirrors(&catalog, &entry.target);
        match &entry.selector {
            ModelFileSelector::Exact(_) | ModelFileSelector::QwenRepository => {
                repositories += 1;
                assert!(!sources.contains(&LocalAsrMirror::GithubRelease));
                assert_eq!(sources.contains(&LocalAsrMirror::Modelscope), entry.modelscope_repository.is_some());
                for source in &sources {
                    assert_eq!(download_mirror(&catalog, &entry.target, Some(*source), "github-release").unwrap(), Some(*source));
                }
            },
            ModelFileSelector::Archive { url, .. } if url.starts_with("https://github.com/") => {
                archives += 1;
                assert_eq!(sources, vec![LocalAsrMirror::GithubRelease]);
                assert_eq!(download_mirror(&catalog, &entry.target, None, "huggingface").unwrap(), Some(LocalAsrMirror::GithubRelease));
                assert!(download_mirror(&catalog, &entry.target, Some(LocalAsrMirror::Huggingface), "huggingface").is_err());
            },
            _ => assert!(sources.is_empty()),
        }
    }
    assert!(repositories > 0 && archives > 0);
}
