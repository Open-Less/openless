//! Deterministic post-polish user correction rule storage and error adaptation.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use openless_domain::correction::{
    CorrectionRule, CorrectionRuleError, CorrectionRuleErrorContext, RuleSource,
};

pub use openless_domain::correction::{apply_correction_rules, apply_rule};

use crate::errors::{BackendError, BackendErrorCode};
use crate::store::{DocHandle, Scope};

/// Validate a non-regex (literal or `{num}` wildcard) correction rule.
pub fn validate_correction_rule_syntax(
    pattern: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    openless_domain::correction::validate_correction_rule_syntax(pattern, replacement)
        .map_err(rule_error_to_backend)
}

/// Validate a correction rule for either literal/`{num}` or regex mode.
pub fn validate_rule_syntax(
    pattern: &str,
    replacement: &str,
    is_regex: bool,
) -> Result<(), BackendError> {
    openless_domain::correction::validate_rule_syntax(pattern, replacement, is_regex)
        .map_err(rule_error_to_backend)
}

fn rule_error_to_backend(error: CorrectionRuleError) -> BackendError {
    let message = error.to_string();
    let mut details = serde_json::Map::new();
    details.insert("kind".into(), serde_json::json!("correction_rule"));
    details.insert("reason".into(), serde_json::json!(error.reason.as_str()));
    if let Some(position) = error.position {
        details.insert("position".into(), serde_json::json!(position));
    }
    if let Some(context) = error.context {
        match context {
            CorrectionRuleErrorContext::Limit { limit, detail } => {
                details.insert("limit".into(), serde_json::json!(limit));
                if let Some(detail) = detail {
                    details.insert("detail".into(), serde_json::json!(detail));
                }
            }
            CorrectionRuleErrorContext::Syntax { detail } => {
                details.insert("detail".into(), serde_json::json!(detail));
            }
            CorrectionRuleErrorContext::CaptureOutOfRange {
                reference,
                capture_count,
            } => {
                details.insert("reference".into(), serde_json::json!(reference));
                details.insert("captureCount".into(), serde_json::json!(capture_count));
            }
            CorrectionRuleErrorContext::UnknownGroup { reference, hint } => {
                details.insert("reference".into(), serde_json::json!(reference));
                if let Some(hint) = hint {
                    details.insert("hint".into(), serde_json::json!(hint));
                }
            }
        }
    }
    let mut backend = BackendError::new(BackendErrorCode::InvalidArgument, message);
    backend.details = Some(serde_json::Value::Object(details));
    backend
}

pub struct CorrectionRuleStore {
    doc: DocHandle,
    lock: Mutex<()>,
}

impl CorrectionRuleStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_scope(Scope::data_dir(data_dir.as_ref().to_path_buf()))
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self::at_scope(Scope::file(path))
    }

    fn at_scope(scope: Scope) -> Self {
        Self {
            doc: DocHandle::open(&scope, "correction-rules.json"),
            lock: Mutex::new(()),
        }
    }

    /// Sync-gate identity of the correction-rule document.
    fn path(&self) -> &Path {
        self.doc.path()
    }

    pub fn list(&self) -> Result<Vec<CorrectionRule>, BackendError> {
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<CorrectionRule>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub(crate) fn sync_replace_all(
        &self,
        records: &[CorrectionRule],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        crate::persistence::guarded_write_for_sync(self.path(), permit, || {
            self.doc
                .store(|tx| crate::store::correction_rows::replace_all(tx, records))
        })
    }

    pub fn add(
        &self,
        pattern: String,
        replacement: String,
    ) -> Result<CorrectionRule, BackendError> {
        self.add_with_mode(pattern, replacement, false)
    }

    pub fn add_with_mode(
        &self,
        pattern: String,
        replacement: String,
        is_regex: bool,
    ) -> Result<CorrectionRule, BackendError> {
        self.save_with_source(
            None,
            pattern,
            replacement,
            None,
            Some(is_regex),
            RuleSource::Manual,
        )
    }

    pub fn add_with_source(
        &self,
        pattern: String,
        replacement: String,
        source: RuleSource,
    ) -> Result<CorrectionRule, BackendError> {
        self.save_with_source(None, pattern, replacement, None, Some(false), source)
    }

    pub(crate) fn save(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        enabled: Option<bool>,
    ) -> Result<CorrectionRule, BackendError> {
        self.save_with_mode(id, pattern, replacement, enabled, None)
    }

    pub(crate) fn save_with_mode(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        enabled: Option<bool>,
        is_regex: Option<bool>,
    ) -> Result<CorrectionRule, BackendError> {
        self.save_with_source(id, pattern, replacement, enabled, is_regex, RuleSource::Manual)
    }

    fn save_with_source(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        enabled: Option<bool>,
        is_regex: Option<bool>,
        source: RuleSource,
    ) -> Result<CorrectionRule, BackendError> {
        let pattern = pattern.trim().to_owned();
        let replacement = replacement.trim().to_owned();
        if id.is_none() {
            validate_rule_syntax(&pattern, &replacement, is_regex.unwrap_or(false))?;
        }
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    if let Some(id) = id {
                        let mut rule = crate::store::correction_rows::load_all(tx)?
                            .into_iter()
                            .find(|rule| rule.id == id)
                            .ok_or_else(|| {
                                BackendError::new(
                                    BackendErrorCode::InvalidArgument,
                                    "correction rule not found",
                                )
                            })?;
                        let next_is_regex = is_regex.unwrap_or(rule.is_regex);
                        validate_rule_syntax(&pattern, &replacement, next_is_regex)?;
                        rule.pattern = pattern;
                        rule.replacement = replacement;
                        rule.enabled = enabled.unwrap_or(rule.enabled);
                        rule.is_regex = next_is_regex;
                        crate::store::correction_rows::update(tx, &rule)?;
                        return Ok(rule);
                    }
                    let rule = CorrectionRule {
                        id: uuid::Uuid::new_v4().to_string(),
                        pattern,
                        replacement,
                        enabled: enabled.unwrap_or(true),
                        created_at: Utc::now().to_rfc3339(),
                        source,
                        is_regex: is_regex.unwrap_or(false),
                    };
                    crate::store::correction_rows::insert_front(tx, &rule)?;
                    Ok(rule)
                })
            },
        )
    }

    pub fn remove(&self, id: &str) -> Result<(), BackendError> {
        self.remove_many([id])
    }

    pub(crate) fn remove_many<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    for id in ids {
                        crate::store::correction_rows::delete(tx, id)?;
                    }
                    Ok(())
                })
            },
        )
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let mut rules = crate::store::correction_rows::load_all(tx)?;
                    let rule = rules.iter_mut().find(|rule| rule.id == id).ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "correction rule not found",
                        )
                    })?;
                    if rule.enabled != enabled {
                        rule.enabled = enabled;
                        crate::store::correction_rows::update(tx, rule)?;
                    }
                    Ok(())
                })
            },
        )
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "correction rule store lock poisoned",
            )
        })
    }

    fn read_locked(&self) -> Result<Vec<CorrectionRule>, BackendError> {
        self.doc
            .load_rows(&[], crate::store::correction_rows::load_all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_rule_defaults_source_and_omits_false_is_regex() {
        let json = r#"{"id":"1","pattern":"甲","replacement":"乙","enabled":true,"createdAt":""}"#;
        let rule: CorrectionRule = serde_json::from_str(json).unwrap();
        assert_eq!(rule.source, RuleSource::Manual);
        assert!(!rule.is_regex);
        let serialized = serde_json::to_value(&rule).unwrap();
        assert!(serialized.get("isRegex").is_none());

        let mut regex_rule = rule;
        regex_rule.is_regex = true;
        assert_eq!(serde_json::to_value(&regex_rule).unwrap()["isRegex"], true);
    }

    #[test]
    fn validates_and_adapts_domain_errors_to_backend_error() {
        let hint = validate_rule_syntax(r"(\d+)", "$1a", true).unwrap_err();
        assert_eq!(hint.code, BackendErrorCode::InvalidArgument);
        let details = hint.details.as_ref().unwrap();
        assert_eq!(details["kind"], "correction_rule");
        assert_eq!(details["reason"], "unknown_capture_group");
        assert_eq!(details["reference"], "$1a");
        assert_eq!(details["hint"], "${1}a");
        assert_eq!(details["position"], 0);

        let oob = validate_rule_syntax(r"(\d+)粒", "x$2例", true).unwrap_err();
        let oob_details = oob.details.as_ref().unwrap();
        assert_eq!(oob_details["reason"], "capture_index_out_of_range");
        assert_eq!(oob_details["captureCount"], 1);
        assert_eq!(oob_details["position"], 1);

        let syntax = validate_rule_syntax("(unclosed", "$1", true).unwrap_err();
        let syntax_details = syntax.details.as_ref().unwrap();
        assert_eq!(syntax_details["reason"], "invalid_regex");
        assert!(syntax_details["detail"].as_str().is_some());
    }

    #[test]
    fn store_round_trips_literal_and_regex_modes() {
        let dir = crate::testing::TestDataDir::new("correction");
        let store = CorrectionRuleStore::at_path(dir.path().join("correction.json"));
        let num_rule = store.add(" {num}粒 ".into(), " {num}例 ".into()).unwrap();
        assert_eq!(num_rule.pattern, "{num}粒");
        assert!(!num_rule.is_regex);

        let regex_rule = store
            .add_with_mode(r" (\d+)粒 ".into(), " $1例 ".into(), true)
            .unwrap();
        assert_eq!(regex_rule.pattern, r"(\d+)粒");
        assert_eq!(regex_rule.replacement, "$1例");
        assert!(regex_rule.is_regex);

        // Legacy edit preserves existing `is_regex` and validates against it.
        assert_eq!(
            store
                .save(Some(&regex_rule.id), r"(\d+)粒".into(), "$2例".into(), None)
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidArgument
        );
        let updated = store
            .save(Some(&regex_rule.id), r"(\d+)\s*粒".into(), "$1例".into(), None)
            .unwrap();
        assert!(updated.is_regex);

        store.set_enabled(&num_rule.id, false).unwrap();
        store.remove(&num_rule.id).unwrap();
        store.remove(&num_rule.id).unwrap();
        store.remove(&regex_rule.id).unwrap();
        assert!(store.list().unwrap().is_empty());
    }
}
