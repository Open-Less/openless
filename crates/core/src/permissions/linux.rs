//! Decode the Linux host's input capability report at its boundary.
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FcitxState {
    #[default]
    Checking,
    Ready,
    PluginMissing,
    DaemonDown,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputState {
    #[default]
    Checking,
    Disabled,
    WaitingForSelection,
    Temporary,
    Enabled,
}

impl InputState {
    pub fn active(self) -> bool {
        !matches!(self, Self::Checking | Self::Disabled)
    }
}

#[derive(Default)]
pub struct LinuxInput {
    pub fcitx: FcitxState,
    pub global: InputState,
    pub text: InputState,
    pub ibus: InputState,
    pub portal: InputState,
}

impl From<Value> for LinuxInput {
    fn from(report: Value) -> Self {
        let plugin = &report["fcitx"];
        let fcitx = if plugin.is_null() {
            FcitxState::Checking
        } else if plugin["hotkeysReady"] == true && plugin["insertionReady"] == true {
            FcitxState::Ready
        } else if plugin["installed"] != true {
            FcitxState::PluginMissing
        } else if plugin["daemonRunning"] != true {
            FcitxState::DaemonDown
        } else {
            FcitxState::Failed
        };
        let state = |id: &str| {
            let entry = &report[id];
            if entry.is_null() {
                InputState::Checking
            } else if entry[if id == "ibus" {
                "registered"
            } else {
                "enabled"
            }] != true
            {
                InputState::Disabled
            } else if id == "ibus" && entry["selected"] != true {
                InputState::WaitingForSelection
            } else if id == "portal" && entry["restoreTokenStored"] != true {
                InputState::Temporary
            } else {
                InputState::Enabled
            }
        };
        Self {
            fcitx,
            global: state("global"),
            text: state("text"),
            ibus: state("ibus"),
            portal: state("portal"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pending_selection_and_temporary_portal_access_are_still_active() {
        let report = LinuxInput::from(json!({
            "fcitx": {"installed": true, "daemonRunning": false},
            "global": {"enabled": false}, "ibus": {"registered": true}, "portal": {"enabled": true}
        }));
        assert_eq!(report.fcitx, FcitxState::DaemonDown);
        assert_eq!(report.global, InputState::Disabled);
        assert_eq!(report.text, InputState::Checking);
        assert_eq!(report.ibus, InputState::WaitingForSelection);
        assert!(report.ibus.active());
        assert_eq!(report.portal, InputState::Temporary);
        assert!(report.portal.active());
    }
}
