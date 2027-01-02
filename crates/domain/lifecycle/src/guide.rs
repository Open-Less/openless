use crate::{PermissionGate, Platform};
use GuideStep::*;
use openless_lifecycle_contract::{
    Onboarding, Permission, PermissionStatus, PreferenceError, PreferenceStore, SavedPreferences,
};
use openless_providers_contract::Pipeline;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use openless_lifecycle_contract::GuideStep;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Proceed,
    Deferred { platform_ready: bool },
    Show(GuideStep),
}

pub use openless_lifecycle_contract::{GuideAction, GuideMove, SetupService};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Stay,
    Moved(GuideStep),
    Defer,
    Exit,
}

pub struct Tutorial<'a> {
    pub id: &'a str,
    pub revision: u64,
    pub max_version: Option<&'a str>,
}

pub struct GuideContext<'a> {
    pub access: &'a PermissionGate,
    pub pipeline: Pipeline,
    pub configured: bool,
    pub hotkey_failed: bool,
    pub shortcut_assigned: bool,
    pub tutorial: Option<Tutorial<'a>>,
    pub app_version: &'a str,
}

const STEPS: [GuideStep; 12] = [
    Welcome,
    Microphone,
    Accessibility,
    InputMonitoring,
    Mode,
    Recognition,
    Polish,
    Shortcut,
    TutorialShortcut,
    TutorialAdvanced,
    TutorialMaterials,
    Finish,
];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer {
    Done,
    Later,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Progress {
    version: u8,
    step: GuideStep,
    name: String,
    #[serde(deserialize_with = "read_answers")]
    answers: BTreeMap<GuideStep, Answer>,
    finished: bool,
}

// A retired answer must not make the remaining release checkpoint unreadable.
fn read_answers<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<GuideStep, Answer>, D::Error> {
    let answers = BTreeMap::<String, serde_json::Value>::deserialize(input)?;
    Ok(answers
        .into_iter()
        .filter_map(|(step, answer)| {
            Some((
                serde_json::from_value(step.into()).ok()?,
                serde_json::from_value(answer).ok()?,
            ))
        })
        .collect())
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            version: 1,
            step: Welcome,
            name: String::new(),
            answers: BTreeMap::new(),
            finished: false,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Checkpoint {
    finished: bool,
    dismissed: bool,
    guide_progress: Option<Progress>,
    tutorials: BTreeMap<String, serde_json::Value>,
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}

enum Session {
    Closed,
    Full,
    Reopened(Option<Progress>),
    Recovery(GuideStep),
    Tutorial,
}

/// The checkpoint holds the full guide document. PreferenceStore projects only
/// the four coarse stages shared with the other lifecycle commands.
pub struct Guide {
    record: Checkpoint,
    session: Session,
}

impl Guide {
    pub fn restore(stage: Onboarding, bytes: &[u8]) -> Result<Self, PreferenceError> {
        let mut record: Checkpoint = if bytes.is_empty() {
            Checkpoint::default()
        } else {
            serde_json::from_slice(bytes).map_err(|_| PreferenceError::Unreadable)?
        };
        if let Some(progress) = &mut record.guide_progress {
            if progress.version != 1 {
                return Err(PreferenceError::Unreadable);
            }
            progress.name = progress.name.chars().take(40).collect();
        } else if matches!(stage, Onboarding::Permissions | Onboarding::ProviderSetup) {
            record.guide_progress = Some(Progress {
                step: if stage == Onboarding::Permissions {
                    Microphone
                } else {
                    Mode
                },
                ..Progress::default()
            });
        }
        record.finished |= stage == Onboarding::Complete
            || record.guide_progress.as_ref().is_some_and(|p| p.finished);
        Ok(Self {
            record,
            session: Session::Closed,
        })
    }

    pub fn checkpoint(&self) -> Vec<u8> {
        serde_json::to_vec(&self.record).expect("guide fields are JSON values and string keys")
    }

    pub fn open(&mut self, ctx: &GuideContext<'_>, can_present: bool) -> Presentation {
        if self.record.dismissed {
            return Presentation::Proceed;
        }
        let first =
            !self.record.finished && (!ctx.configured || self.record.guide_progress.is_some());
        let recovery = recovery_step(ctx.access);
        let repair = ctx.access.platform() == Platform::Windows && ctx.hotkey_failed;
        if !first && recovery.is_none() && !repair && !self.tutorial_due(ctx) {
            return Presentation::Proceed;
        }
        if !can_present {
            return Presentation::Deferred {
                platform_ready: !first && recovery.is_none(),
            };
        }
        self.session = if first {
            Session::Full
        } else if repair {
            self.progress().step = Shortcut;
            Session::Full
        } else if let Some(step) = recovery {
            Session::Recovery(step)
        } else {
            self.progress().step = TutorialShortcut;
            Session::Tutorial
        };
        self.adapt(ctx);
        Presentation::Show(self.step())
    }

    pub fn reopen(&mut self) {
        self.session = Session::Reopened(self.record.guide_progress.replace(Progress::default()));
    }

    pub fn set_name(&mut self, input: &str) {
        self.progress().name = input.trim().chars().take(40).collect();
    }

    pub fn name(&self) -> &str {
        self.record.guide_progress.as_ref().map_or("", |p| &p.name)
    }

    pub fn steps(&self, ctx: &GuideContext<'_>) -> Vec<GuideStep> {
        STEPS
            .into_iter()
            .filter(|step| self.visible(*step, ctx))
            .collect()
    }

    pub fn step(&self) -> GuideStep {
        if let Session::Recovery(step) = self.session {
            return step;
        }
        self.record
            .guide_progress
            .as_ref()
            .map_or(Welcome, |p| p.step)
    }

    pub fn dismissed(&self) -> bool {
        self.record.dismissed || self.record.finished
    }

    pub fn pending(&self) -> bool {
        self.record
            .guide_progress
            .as_ref()
            .is_some_and(|p| p.answers.values().any(|a| *a == Answer::Later))
    }
    pub fn done(&self, step: GuideStep) -> bool {
        self.record
            .guide_progress
            .as_ref()
            .and_then(|p| p.answers.get(&step))
            == Some(&Answer::Done)
    }

    pub fn action(&self, ctx: &GuideContext<'_>) -> GuideAction {
        if matches!(self.session, Session::Closed) {
            return GuideAction::Blocked;
        }
        match self.step() {
            Finish => GuideAction::Finish,
            Microphone | Accessibility | InputMonitoring => {
                let required = match self.step() {
                    Microphone => Permission::Microphone,
                    Accessibility => Permission::DocumentAccess,
                    _ => Permission::GlobalInput,
                };
                match ctx.access.status(required) {
                    Some(Ok(PermissionStatus::Granted | PermissionStatus::NotRequired)) => {
                        GuideAction::Continue
                    }
                    Some(Ok(_)) => GuideAction::Authorize(required),
                    _ => GuideAction::Blocked,
                }
            }
            Mode if ctx.pipeline == Pipeline::DeepSeekUnified => GuideAction::Blocked,
            Recognition => GuideAction::Check(if ctx.pipeline == Pipeline::Multimodal {
                SetupService::Omni
            } else {
                SetupService::Asr
            }),
            Polish => GuideAction::Check(SetupService::Polish),
            Shortcut if !ctx.shortcut_assigned => GuideAction::Blocked,
            _ => GuideAction::Continue,
        }
    }

    /// Done acknowledges the service check requested by action(). Permissions
    /// always require an actual observation, even after a successful prompt.
    pub fn navigate(&mut self, movement: GuideMove, ctx: &GuideContext<'_>) -> bool {
        if matches!(self.session, Session::Closed) {
            return false;
        }
        self.adapt(ctx);
        let current = self.step();
        let steps = self.steps(ctx);
        let Some(index) = steps.iter().position(|step| *step == current) else {
            return false;
        };
        let next = match movement {
            GuideMove::Jump(target) if steps.contains(&target) => target,
            GuideMove::Jump(_) => return false,
            GuideMove::Back => steps[index.saturating_sub(1)],
            GuideMove::Done | GuideMove::Later => {
                if current == Finish
                    || (movement == GuideMove::Done
                        && matches!(
                            self.action(ctx),
                            GuideAction::Blocked | GuideAction::Authorize(_)
                        ))
                {
                    return false;
                }
                self.progress().answers.insert(
                    current,
                    if movement == GuideMove::Done {
                        Answer::Done
                    } else {
                        Answer::Later
                    },
                );
                steps[index + 1]
            }
        };
        self.progress().step = next;
        if matches!(self.session, Session::Recovery(_)) {
            self.session = Session::Full;
        }
        true
    }

    pub fn adapt(&mut self, ctx: &GuideContext<'_>) {
        if !self.visible(self.step(), ctx) {
            self.progress().step = if matches!(self.session, Session::Tutorial) {
                TutorialShortcut
            } else {
                Recognition
            };
        }
    }

    pub fn leave(&mut self, finished: bool, ctx: &GuideContext<'_>) -> bool {
        if matches!(self.session, Session::Closed) || (finished && self.step() != Finish) {
            return false;
        }
        let mode = std::mem::replace(&mut self.session, Session::Closed);
        if !finished && let Session::Reopened(previous) = mode {
            self.record.guide_progress = previous;
            return false;
        }
        let complete = finished || matches!(mode, Session::Tutorial);
        self.record.finished = complete;
        self.record.dismissed = !complete;
        self.progress().finished = finished;
        if (complete || self.step() >= TutorialShortcut)
            && let Some(tutorial) = &ctx.tutorial
        {
            self.record.tutorials.insert(
                tutorial.id.into(),
                serde_json::json!({
                    "revision": tutorial.revision, "appVersion":ctx.app_version,"skipped":!complete,
                }),
            );
        }
        true
    }

    pub fn recover(&mut self, access: &PermissionGate, dialog: bool) -> Recovery {
        let Session::Recovery(current) = self.session else {
            return Recovery::Stay;
        };
        let missing = access.missing();
        let required = match current {
            Accessibility => Permission::DocumentAccess,
            InputMonitoring => Permission::GlobalInput,
            _ => Permission::Microphone,
        };
        if missing.contains(&required)
            || !matches!(
                access.status(required),
                Some(Ok(PermissionStatus::Granted | PermissionStatus::NotRequired))
            )
        {
            return Recovery::Stay;
        }
        if let Some(next) = recovery_step(access) {
            self.session = Session::Recovery(next);
            return Recovery::Moved(next);
        }
        if dialog {
            return Recovery::Defer;
        }
        self.session = Session::Closed;
        Recovery::Exit
    }

    /// Pair this stage with checkpoint() when committing an exact resume point.
    pub fn stage(&self) -> Onboarding {
        if self.record.finished {
            Onboarding::Complete
        } else {
            match self.step() {
                Welcome => Onboarding::Welcome,
                Microphone | Accessibility | InputMonitoring => Onboarding::Permissions,
                _ => Onboarding::ProviderSetup,
            }
        }
    }

    /// Save the coarse stage. The caller retains checkpoint() for exact step resume.
    pub async fn persist(
        &self,
        store: &dyn PreferenceStore,
        saved: &SavedPreferences,
    ) -> Result<SavedPreferences, PreferenceError> {
        let onboarding = self.stage();
        if onboarding == saved.settings.onboarding {
            return Ok(saved.clone());
        }
        let mut settings = saved.settings.clone();
        settings.onboarding = onboarding;
        let revision = store.save(Some(saved.revision), settings.clone()).await?;
        Ok(SavedPreferences { settings, revision })
    }

    fn progress(&mut self) -> &mut Progress {
        self.record.guide_progress.get_or_insert_default()
    }

    fn visible(&self, step: GuideStep, ctx: &GuideContext<'_>) -> bool {
        (!matches!(self.session, Session::Tutorial) || step >= TutorialShortcut)
            && (!matches!(step, Accessibility | InputMonitoring)
                || ctx.access.platform() == Platform::MacOs)
            && (step != Polish || ctx.pipeline != Pipeline::Multimodal)
    }

    fn tutorial_due(&self, ctx: &GuideContext<'_>) -> bool {
        let Some(tutorial) = &ctx.tutorial else {
            return false;
        };
        if let Some(limit) = tutorial.max_version {
            let (Ok(version), Ok(max)) = (Version::parse(ctx.app_version), Version::parse(limit))
            else {
                return false;
            };
            if version > max {
                return false;
            }
        }
        let seen = self
            .record
            .tutorials
            .get(tutorial.id)
            .and_then(|entry| entry["revision"].as_u64())
            .unwrap_or(0);
        seen < tutorial.revision
    }
}

fn recovery_step(access: &PermissionGate) -> Option<GuideStep> {
    if access.platform() == Platform::MacOs
        && matches!(
            access.status(Permission::DocumentAccess),
            Some(Ok(
                PermissionStatus::Denied | PermissionStatus::PromptRequired
            ))
        )
    {
        return Some(Accessibility);
    }
    access.missing().first().map(|permission| {
        if *permission == Permission::GlobalInput {
            InputMonitoring
        } else {
            Microphone
        }
    })
}
