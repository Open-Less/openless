use super::*;

pub(super) fn valid(destination: &StyleDestination) -> bool {
    match destination {
        StyleDestination::Application(app) => !app.0.trim().is_empty(),
        StyleDestination::BrowserScene { domain, browser } => {
            browser.as_ref().is_none_or(|b| !b.0.trim().is_empty())
                && domain.trim_end_matches('.').split('.').all(|label| {
                    !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '-')
                })
        }
    }
}

fn matches_domain(host: &str, domain: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    !domain.is_empty()
        && host
            .strip_suffix(&domain)
            .is_some_and(|left| left.is_empty() || left.ends_with('.'))
}

pub fn route(s: &KnowledgeState, app: &str, domain: Option<&str>, skip: bool) -> Option<StyleId> {
    if skip {
        return s.active_style;
    }
    s.routing_rules
        .iter()
        .filter(|r| r.enabled && s.styles.iter().any(|p| p.id == r.style))
        .filter(|r| match &r.destination {
            StyleDestination::Application(id) => id.0 == app,
            StyleDestination::BrowserScene {
                browser,
                domain: pattern,
            } => {
                browser.as_ref().is_none_or(|id| id.0 == app)
                    && domain.is_some_and(|d| matches_domain(d, pattern))
            }
        })
        .min_by_key(|r| (r.priority, r.id.0))
        .map(|r| r.style)
        .or(s.active_style)
}
