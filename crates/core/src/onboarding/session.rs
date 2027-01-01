use super::{microphone_needed, permitted, DesktopPlatform, GuideSave, Permission, Progress};
use crate::{
    permissions::PermissionTarget,
    shared_types::{effective_pipeline_mode, CredentialsStatus, PipelineMode, UserPreferences},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuideStep {
    Welcome,
    Microphone,
    Accessibility,
    Mode,
    Recognition,
    Polish,
    Shortcut,
    #[serde(alias = "features")]
    TutorialShortcut,
    TutorialAdvanced,
    TutorialMaterials,
    Finish,
}

impl GuideStep {
    pub(super) const ALL: [Self; 11] = [
        Self::Welcome,
        Self::Microphone,
        Self::Accessibility,
        Self::Mode,
        Self::Recognition,
        Self::Polish,
        Self::Shortcut,
        Self::TutorialShortcut,
        Self::TutorialAdvanced,
        Self::TutorialMaterials,
        Self::Finish,
    ];

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Microphone => "microphone",
            Self::Accessibility => "accessibility",
            Self::Mode => "mode",
            Self::Recognition => "recognition",
            Self::Polish => "polish",
            Self::Shortcut => "shortcut",
            Self::TutorialShortcut => "tutorialShortcut",
            Self::TutorialAdvanced => "tutorialAdvanced",
            Self::TutorialMaterials => "tutorialMaterials",
            Self::Finish => "finish",
        }
    }

    pub fn is_tutorial(self) -> bool {
        matches!(
            self,
            Self::TutorialShortcut | Self::TutorialAdvanced | Self::TutorialMaterials
        )
    }

    pub fn service(self, prefs: &UserPreferences) -> Option<SetupService> {
        match self {
            Self::Polish => Some(SetupService::Polish),
            Self::Recognition if multimodal(prefs) => Some(SetupService::Omni),
            Self::Recognition => Some(SetupService::Asr),
            _ => None,
        }
    }

    pub fn action(
        self,
        prefs: &UserPreferences,
        mic: Option<Permission>,
        access: Option<Permission>,
    ) -> Option<GuideAction> {
        use GuideAction::*;
        match self {
            Self::Finish => Some(Finish),
            Self::Microphone if matches!(mic, None | Some(Permission::NoDevice)) => None,
            Self::Microphone if !mic.is_some_and(permitted) => {
                Some(Authorize(PermissionTarget::Microphone))
            }
            Self::Accessibility if access.is_none() => None,
            Self::Accessibility if !access.is_some_and(permitted) => {
                Some(Authorize(PermissionTarget::Accessibility))
            }
            Self::Mode if prefs.pipeline_mode == PipelineMode::Deepseek => None,
            Self::Shortcut if prefs.dictation_hotkey.is_unassigned() => None,
            _ => Some(self.service(prefs).map_or(Continue, Check)),
        }
    }
}

pub fn pipeline(prefs: &UserPreferences) -> PipelineMode {
    effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode)
}

pub fn pipeline_edits(mode: PipelineMode) -> [(&'static str, serde_json::Value); 2] {
    [
        ("/pipelineMode", serde_json::json!(mode)),
        (
            "/multimodalPipelineEnabled",
            (mode == PipelineMode::Multimodal).into(),
        ),
    ]
}

pub fn multimodal(prefs: &UserPreferences) -> bool {
    pipeline(prefs) == PipelineMode::Multimodal
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupService {
    Asr,
    Omni,
    Polish,
}

impl SetupService {
    pub fn ready(self, status: &CredentialsStatus) -> bool {
        match self {
            Self::Polish => status.polish_ready(),
            Self::Asr | Self::Omni => status.recognition_ready(),
        }
    }

    pub fn configured_provider(self, status: &CredentialsStatus) -> Option<&str> {
        if !self.ready(status) {
            return None;
        }
        let id = match self {
            Self::Polish => &status.active_llm_provider,
            Self::Asr => &status.active_asr_provider,
            Self::Omni => return None,
        }
        .trim();
        (!id.is_empty()).then_some(id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideAction {
    Continue,
    Authorize(PermissionTarget),
    Check(SetupService),
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideMove {
    Back,
    Done,
    Later,
    Jump(GuideStep),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuideMode {
    #[default]
    Full,
    Reopened,
    Tutorial,
    Recovery {
        finished: bool,
    },
}

#[derive(Default)]
pub struct GuideSession {
    pub(super) progress: Progress,
    pub(super) mode: GuideMode,
}

impl GuideSession {
    pub const NAME_LIMIT: usize = 40;

    pub fn reopened() -> Self {
        Self {
            mode: GuideMode::Reopened,
            ..Self::default()
        }
    }

    pub fn step(&self) -> GuideStep {
        self.progress.step
    }

    pub fn name(&self) -> &str {
        &self.progress.name
    }

    pub fn set_name(&mut self, input: &str) {
        self.progress.name = input.trim().chars().take(Self::NAME_LIMIT).collect();
    }

    pub fn done(&self, step: GuideStep) -> bool {
        self.progress
            .answers
            .get(step.id())
            .is_some_and(|v| v == "done")
    }

    pub fn has_pending(&self) -> bool {
        self.progress.answers.values().any(|v| v == "later")
    }

    pub fn steps(&self, platform: DesktopPlatform, prefs: &UserPreferences) -> Vec<GuideStep> {
        GuideStep::ALL
            .into_iter()
            .filter(|step| {
                (self.mode != GuideMode::Tutorial
                    || step.is_tutorial()
                    || *step == GuideStep::Finish)
                    && (platform == DesktopPlatform::MacOs || *step != GuideStep::Accessibility)
                    && (!multimodal(prefs) || *step != GuideStep::Polish)
            })
            .collect()
    }

    pub fn resume(&mut self, platform: DesktopPlatform, prefs: &UserPreferences) {
        if !self.steps(platform, prefs).contains(&self.step()) {
            self.progress.step = GuideStep::Recognition;
        }
    }

    pub fn navigate(
        &mut self,
        movement: GuideMove,
        platform: DesktopPlatform,
        prefs: &UserPreferences,
    ) -> Option<GuideSave> {
        let steps = self.steps(platform, prefs);
        let index = steps
            .iter()
            .position(|step| *step == self.step())
            .unwrap_or_default();
        self.progress.step = match movement {
            GuideMove::Jump(target) if steps.contains(&target) => target,
            GuideMove::Jump(_) => return None,
            GuideMove::Back => steps[index.saturating_sub(1)],
            GuideMove::Done | GuideMove::Later => {
                let answer = if movement == GuideMove::Done {
                    "done"
                } else {
                    "later"
                };
                self.progress
                    .answers
                    .insert(self.step().id().to_owned(), answer.to_owned());
                steps[(index + 1).min(steps.len() - 1)]
            }
        };
        self.stop_recovery();
        Some(GuideSave {
            progress: self.progress.clone(),
            leave: None,
        })
    }

    pub fn leave(&mut self, finished: bool) -> Option<GuideSave> {
        self.progress.finished = finished;
        self.stop_recovery();
        (self.mode != GuideMode::Reopened || finished).then(|| GuideSave {
            progress: self.progress.clone(),
            leave: Some(finished || self.mode == GuideMode::Tutorial),
        })
    }

    pub fn recovering(&self) -> bool {
        matches!(self.mode, GuideMode::Recovery { .. })
    }

    pub fn stop_recovery(&mut self) {
        if self.recovering() {
            self.mode = GuideMode::Full;
        }
    }

    pub fn waits_for_access(&self, platform: DesktopPlatform, access: Option<Permission>) -> bool {
        if self.recovering() {
            return platform == DesktopPlatform::MacOs && access != Some(Permission::Granted);
        }
        matches!(
            self.step(),
            GuideStep::Welcome | GuideStep::Microphone | GuideStep::Accessibility
        ) || access != Some(Permission::Granted)
    }

    pub fn recover(
        &mut self,
        platform: DesktopPlatform,
        access: Option<Permission>,
        mic: Option<Permission>,
        has_dialog: bool,
    ) -> RecoveryAction {
        let GuideMode::Recovery { finished } = self.mode else {
            return RecoveryAction::Stay;
        };
        let require_access = platform == DesktopPlatform::MacOs;
        let access_needed = require_access && access.is_some_and(|p| !permitted(p));
        let mic_needed = mic.is_some_and(|p| microphone_needed(p, finished));
        match self.step() {
            GuideStep::Accessibility if access_needed || (require_access && access.is_none()) => {
                RecoveryAction::Stay
            }
            GuideStep::Accessibility if mic_needed => {
                self.progress.step = GuideStep::Microphone;
                RecoveryAction::Moved
            }
            GuideStep::Microphone if mic_needed => RecoveryAction::Stay,
            GuideStep::Microphone if access_needed => {
                self.progress.step = GuideStep::Accessibility;
                RecoveryAction::Moved
            }
            GuideStep::Microphone if mic.is_none() => RecoveryAction::Stay,
            GuideStep::Accessibility | GuideStep::Microphone if has_dialog => RecoveryAction::Defer,
            GuideStep::Accessibility | GuideStep::Microphone => RecoveryAction::Exit,
            _ => RecoveryAction::Stay,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    Stay,
    Moved,
    Defer,
    Exit,
}
