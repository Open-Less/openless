//! Pure view-model helpers for OpenLess first-run experience & onboarding.

use openless_core::onboarding::GuideStep;

/// Verified OpenLess documentation URLs scoped to the active onboarding step.
pub(super) fn guide_docs_url(chinese: bool, step: GuideStep) -> &'static str {
    if step.is_tutorial() {
        if chinese {
            "https://openless.top/zh/docs/voice-input/"
        } else {
            "https://openless.top/en/docs/voice-input/"
        }
    } else if matches!(
        step,
        GuideStep::Recognition | GuideStep::Polish | GuideStep::Mode | GuideStep::Finish
    ) {
        if chinese {
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_ZH
        } else {
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_EN
        }
    } else if chinese {
        "https://openless.top/zh/docs/"
    } else {
        "https://openless.top/en/docs/"
    }
}

/// Returns 1-indexed `(current, total)` step position for the active flow.
pub(super) fn step_progress(steps: &[GuideStep], current: GuideStep) -> (usize, usize) {
    let total = steps.len().max(1);
    let idx = steps.iter().position(|s| *s == current).unwrap_or(0);
    (idx + 1, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use GuideStep::*;

    #[test]
    fn bundled_tutorial_contains_each_guide_page() {
        let pages = &crate::guide::MANIFEST.pages;
        for step in [TutorialShortcut, TutorialAdvanced, TutorialMaterials] {
            assert!(pages.iter().any(|page| page["id"] == step.id()));
        }
    }

    #[test]
    fn docs_urls_point_to_verified_openless_paths() {
        assert_eq!(
            guide_docs_url(true, TutorialShortcut),
            "https://openless.top/zh/docs/voice-input/"
        );
        assert_eq!(
            guide_docs_url(false, TutorialAdvanced),
            "https://openless.top/en/docs/voice-input/"
        );
        assert_eq!(
            guide_docs_url(true, Recognition),
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_ZH
        );
        assert_eq!(
            guide_docs_url(false, Finish),
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_EN
        );
        assert_eq!(
            guide_docs_url(true, Welcome),
            "https://openless.top/zh/docs/"
        );
        assert_eq!(
            guide_docs_url(false, Welcome),
            "https://openless.top/en/docs/"
        );
    }

    #[test]
    fn step_progress_is_one_based_and_clamped() {
        let steps = [Welcome, Microphone, Finish];
        assert_eq!(step_progress(&steps, Welcome), (1, 3));
        assert_eq!(step_progress(&steps, Microphone), (2, 3));
        assert_eq!(step_progress(&steps, Finish), (3, 3));
        assert_eq!(step_progress(&steps, Shortcut), (1, 3));
        assert_eq!(step_progress(&[], Welcome), (1, 1));
    }
}
