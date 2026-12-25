use super::{Workspace, rail, transcript_tail};
use gpui::Context;
use openless_capsule::TranscriptStyle;
use openless_core::ports::{WindowCommand, WindowState};
use std::rc::Rc;

impl Workspace {
    pub(crate) fn window_command(
        &mut self,
        command: WindowCommand,
        cx: &mut Context<Self>,
    ) -> Result<WindowState, String> {
        let check_recording = |session| {
            if self.overlay.preview
                || self.overlay.owner != Some(session)
                || self.overlay.windows.is_empty()
                || self.desktop.core.snapshot().dictation.session_id != Some(session)
            {
                return Err("Recording has changed".to_owned());
            }
            Ok(())
        };
        match command {
            WindowCommand::Snapshot => {}
            WindowCommand::FocusAsk | WindowCommand::ExpandAsk(_) => {
                return Err("Ask Anything is currently disabled".into());
            }
            WindowCommand::DismissFallback { presentation } => {
                let (epoch, _) = self
                    .overlay
                    .cards
                    .fallback_size(cx)
                    .ok_or("No insertion fallback is visible")?;
                if presentation.is_some_and(|id| id != epoch) {
                    return Err("Insertion fallback has changed".into());
                }
                self.dismiss_feedback(epoch, cx);
            }
            WindowCommand::Menu {
                session,
                kind,
                open,
            } => {
                check_recording(session)?;
                let mut applied = false;
                for window in &self.overlay.windows {
                    applied |= window
                        .update(cx, |panel, _, cx| panel.set_picker(session, kind, open, cx))
                        .unwrap_or(false);
                }
                if !applied {
                    return Err("Recording menu unavailable".into());
                }
            }
            WindowCommand::Transcript { session, visible } => {
                check_recording(session)?;
                let overlay = &mut self.overlay;
                let frame = overlay
                    .frame
                    .as_mut()
                    .filter(|v| !v.leaving && v.interactive)
                    .ok_or("No active recording window")?;
                if visible && !frame.show_transcript {
                    return Err("Live transcript is disabled".into());
                }
                overlay.caption_hidden = (!visible).then_some(session);
                let frame = Rc::make_mut(frame);
                frame.transcript_hidden = !visible;
                frame.transcript = if visible {
                    let text = overlay.transcript.text();
                    #[cfg(target_os = "linux")]
                    let text = overlay.local_caption.text(text, frame.state.phase == "polishing");
                    transcript_tail(text, rail::tail_limit(frame.transcript_style))
                } else {
                    String::new()
                };
                overlay.refresh(self.lang, cx);
            }
        }
        let overlay = &self.overlay;
        let active = overlay
            .frame
            .as_ref()
            .filter(|f| !overlay.preview && !f.leaving && !overlay.windows.is_empty());
        Ok(WindowState {
            session: active.and(overlay.owner),
            transcript_visible: active.is_some_and(|f| {
                if f.transcript_style == TranscriptStyle::Aurora {
                    rail::aurora_band_present(
                        f.show_transcript,
                        f.transcript_hidden,
                        f.state.selection_polish,
                        f.leaving,
                        &f.state.phase,
                        f.state.warming,
                    )
                } else {
                    f.show_transcript && !f.transcript_hidden && !f.transcript.is_empty()
                }
            }),
            menu: overlay
                .windows
                .iter()
                .find_map(|handle| handle.read(cx).ok()?.active_picker()),
            fallback: overlay.cards.fallback_size(cx),
        })
    }
}
