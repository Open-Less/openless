use super::Dispatch;
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub(super) struct ShortcutSession {
    pub(super) dispatch: Arc<Dispatch>,
    pub(super) shared_owner: Arc<Mutex<Option<String>>>,
    pub(super) owner: Option<String>,
}

impl ShortcutSession {
    pub(super) fn set(&mut self, args: &Value) -> Result<Value, String> {
        let active = args["active"].as_bool().ok_or("missing active")?;
        let owner = args["owner"]
            .as_str()
            .filter(|owner| !owner.is_empty())
            .ok_or("missing owner")?;
        let mut current = self
            .shared_owner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active {
            if current.as_deref().is_some_and(|current| current != owner) {
                return Err("Another shortcut editor is active".into());
            }
            *current = Some(owner.to_owned());
            self.owner = Some(owner.to_owned());
        } else if current.as_deref().is_some_and(|current| current != owner)
            || self.owner.as_deref() != Some(owner)
        {
            return Ok(Value::Null);
        }
        let result = (self.dispatch)("set_shortcut_recording_active", args);
        if !active || result.is_err() {
            *current = None;
            if result.is_ok() {
                self.owner = None;
            }
        }
        result
    }
}

impl Drop for ShortcutSession {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let dispatch = self.dispatch.clone();
        let shared_owner = self.shared_owner.clone();
        tokio::task::spawn_blocking(move || {
            let mut current = shared_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if current.is_none() || current.as_ref() == Some(&owner) {
                let args = serde_json::json!({"active":false,"owner":owner});
                if let Err(error) = dispatch("set_shortcut_recording_active", &args) {
                    log::warn!("desktop shortcut release failed: {error}");
                }
                *current = None;
            }
        });
    }
}
