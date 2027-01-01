use super::*;
use crate::ui::ToastTone;

impl Workspace {
    pub(crate) fn control_recording(&self, id: SessionId, cancel: bool) {
        let core = self.desktop.core.clone();
        let action = if cancel {
            RecordingControlAction::Cancel
        } else {
            RecordingControlAction::Stop
        };
        let active = core.snapshot().dictation.session_id;
        let Some(request) = self.overlay.jobs.control_request(active, id, action) else {
            return;
        };
        tokio::spawn(async move {
            if let Err(error) = request.execute(&core).await {
                log::debug!("Recording control: {:?}", error.code);
            }
        });
    }

    pub(crate) fn selection_notice_with_phase(
        &mut self,
        phase: Phase,
        text: SharedString,
        cx: &mut Context<Self>,
    ) {
        if phase == Phase::Error && text.chars().count() > 26 {
            let spec = crate::notifications::NotificationSpec::new(
                self.t("desktop.selectionNoticeTitle"),
                text.clone(),
                crate::notifications::NotifKind::Warning,
            )
            .action(
                crate::notifications::NotifAction::primary(
                    self.t("desktop.viewHistory"),
                    std::rc::Rc::new(|s, _, cx| s.go(crate::shell::Page::History, cx)),
                )
                .hide_in_history(),
            );
            self.notify(spec, cx);
        }
        if self.overlay.audio.is_none() && !self.overlay.preview {
            self.selection_notice(phase, text, 0, cx);
        } else {
            self.toast_status(
                text,
                if phase == Phase::Error {
                    ToastTone::Error
                } else {
                    ToastTone::Done
                },
                cx,
            );
        }
    }

    pub(crate) fn dismiss_selection_notice(&mut self, cx: &mut Context<Self>) {
        if self.overlay.frame.as_ref().is_some_and(|f| {
            f.state.selection_polish && !f.leaving && super::panel::processing(&f.state.phase)
        }) {
            self.dismiss_after(0, cx);
        }
    }

    fn selection_notice(
        &mut self,
        phase: Phase,
        text: SharedString,
        seq: u64,
        cx: &mut Context<Self>,
    ) {
        let mut status = payload(&State::default());
        status.state = phase;
        status.message = Some(text.to_string());
        status.selection_polish = true;
        status.session_id = self
            .overlay
            .frame
            .as_ref()
            .filter(|f| f.state.selection_polish && !f.session_id.is_empty())
            .map(|f| f.session_id.clone());
        self.present_capsule(status, seq, cx);
    }
}
