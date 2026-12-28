use super::*;

impl Desktop {
    pub(crate) fn recording_control(&self, id: SessionId, cancel: bool) {
        let core = self.core.clone();
        tokio::spawn(async move {
            let result = if cancel {
                core.cancel_dictation(Some(id)).await
            } else {
                core.stop_dictation_session(id).await.map(|_| ())
            };
            if let Err(error) = result {
                log::debug!("Recording control: {:?}", error.code);
            }
        });
    }
}

impl Workspace {
    pub(crate) fn control_recording(&mut self, id: SessionId, cancel: bool, cx: &mut Context<Self>) {
        if self.voice_qa_intercept_capsule_control(id, cancel, cx) {
            return;
        }
        if self.desktop.core.snapshot().dictation.session_id == Some(id)
            || self
                .overlay
                .jobs
                .iter()
                .any(|job| job.session_id == Some(id))
        {
            self.desktop.recording_control(id, cancel);
        }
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
            .action(crate::notifications::NotifAction::primary(
                self.t("desktop.viewHistory"),
                std::rc::Rc::new(|s, _, cx| s.go(crate::shell::Page::History, cx)),
            ));
            self.notify(spec, cx);
        }
        if self.overlay.audio.is_none() && !self.overlay.preview {
            self.selection_notice(phase, text, 0, cx);
        } else {
            self.toast(text, phase == Phase::Error, cx);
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
