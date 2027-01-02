//! An Ask panel can outlive one capture. Every callback belongs to a particular
//! request, including during the gap between admission and the first receipt.
use super::*;
use crate::runtime::Admission;
use std::collections::HashMap;

#[derive(Default, Clone, Copy)]
struct Identities {
    thread: Option<SessionId>,
    capture: Option<SessionId>,
}
impl Identities {
    fn has(&self, id: SessionId) -> bool {
        self.thread == Some(id) || self.capture == Some(id)
    }
}
#[derive(Default)]
pub(super) struct Panel {
    active: Identities,
    dismissed: Identities,
    picker: Option<Generation>,
    flights: HashMap<RequestId, Flight>,
    starting: Option<RequestId>,
}
struct Flight {
    admission: Admission,
    operation: Option<OperationId>,
}

impl Desktop {
    pub(super) fn ask_scope(&self) -> Id {
        let ids = self.overlay.ask.active;
        identity(("assist", ids.thread, ids.capture, self.overlay.computer))
    }
    pub(super) fn pick_attachment(&mut self) {
        let ticket = Generation(self.new_id());
        self.overlay.ask.picker = Some(ticket);
        self.effects.push(Effect::Pick(Picker::Attachment(ticket)));
    }
    pub(crate) fn picked_attachment(
        &mut self,
        ticket: Generation,
        location: LocationId,
        label: String,
    ) {
        if self.overlay.show_qa && self.overlay.ask.picker == Some(ticket) {
            self.overlay.ask.picker = None;
            self.overlay.attachments.push((location, label));
        }
    }
    pub(super) fn observe_ask(&mut self, state: &AssistState) -> bool {
        let panel = &self.overlay.ask;
        let current = panel.active;
        let (owner, capture) = match state {
            AssistState::Listening {
                session,
                task: VoiceTask::Ask { conversation, .. },
            } => (conversation.unwrap_or(*session), Some(*session)),
            AssistState::Conversation { session, .. } => (*session, None),
            AssistState::Working(id) if panel.dismissed.has(*id) => return false,
            AssistState::Working(id) if current.has(*id) => return true,
            _ => {
                if self.overlay.show_qa {
                    self.release_panel();
                    self.overlay.show_qa = false
                }
                return true;
            }
        };
        if panel.dismissed.has(owner) || capture.is_some_and(|c| panel.dismissed.has(c)) {
            return false;
        }
        if current.thread.is_some_and(|id| id != owner) {
            self.release_panel()
        }
        self.overlay.ask.active.thread = Some(owner);
        if let Some(c) = capture {
            if self.overlay.ask.active.capture != Some(c) {
                self.overlay.ask.picker = None;
            }
            self.overlay.ask.active.capture = Some(c);
            self.overlay.ask.starting = None;
        }
        true
    }
    pub(super) fn release_panel(&mut self) {
        let panel = &mut self.overlay.ask;
        if panel.active.thread.is_some() {
            panel.dismissed = std::mem::take(&mut panel.active)
        }
        panel.picker = None;
        let started = panel.starting.take();
        let flights = std::mem::take(&mut panel.flights);
        if let Some(request) = started
            && !flights.contains_key(&request)
        {
            self.retire_ask(Command::CancelAsk(request))
        }
        for (request, flight) in flights {
            if !flight.admission.revoke() {
                continue;
            }
            if flight.operation.is_none() || started == Some(request) {
                self.retire_ask(Command::CancelAsk(request))
            }
            if let Some(id) = flight.operation {
                self.retire_ask(Command::Cancel(id))
            }
        }
        self.overlay.prompt.clear();
        self.overlay.attachments.clear();
        self.overlay.web = false;
        self.overlay.queued.clear();
        self.overlay.waiting_for = None;
    }
    fn take_files(&mut self) -> Vec<LocationId> {
        self.overlay.ask.picker = None;
        std::mem::take(&mut self.overlay.attachments)
            .into_iter()
            .map(|a| a.0)
            .collect()
    }
    pub(super) fn ask(&mut self) {
        if self.overlay.prompt.trim().is_empty() {
            return;
        }
        let owner = self.overlay.ask.active.thread;
        let command = AssistCommand::Ask {
            conversation: owner,
            prompt: Prompt::Text(std::mem::take(&mut self.overlay.prompt)),
            attachments: self.take_files(),
            allow_web_fallback: self.overlay.web,
        };
        if self.overlay.waiting_for.is_some()
            || matches!(
                self.overlay.assist,
                Some(AssistState::Working(_) | AssistState::Listening { .. })
            )
        {
            self.overlay.waiting_for = owner;
            self.overlay.queued.push_back(command)
        } else {
            self.send_ask(command)
        }
    }
    pub(super) fn ask_voice(&mut self) {
        if let Some(AssistState::Listening {
            session,
            task: VoiceTask::Ask { .. },
        }) = self.overlay.assist.as_ref()
        {
            if self.overlay.waiting_for.is_none() {
                self.overlay.ask.picker = None;
                self.send_ask(AssistCommand::StopVoice(*session));
            }
        } else if self.overlay.ask.starting.is_none()
            && self.overlay.waiting_for.is_none()
            && !matches!(self.overlay.assist, Some(AssistState::Working(_)))
        {
            let task = VoiceTask::Ask {
                conversation: self.overlay.ask.active.thread,
                attachments: self.take_files(),
                allow_web_fallback: self.overlay.web,
            };
            self.send_ask(AssistCommand::StartVoice(task))
        }
    }
    pub(super) fn send_ask(&mut self, command: AssistCommand) {
        let admission = self.admission();
        let request = admission.id;
        if matches!(command, AssistCommand::StartVoice(_)) {
            self.overlay.ask.starting = Some(request)
        } else {
            self.overlay.waiting_for = self.overlay.ask.active.thread;
        }
        self.overlay.ask.flights.insert(
            request,
            Flight {
                admission: admission.clone(),
                operation: None,
            },
        );
        self.dispatch_tracked(
            Some(admission),
            Command::Assist(command),
            move |d| {
                d.failed_ask(request);
            },
            move |d, id| {
                if let Some(flight) = d.overlay.ask.flights.get_mut(&request) {
                    flight.operation = Some(id)
                } else {
                    d.retire_ask(Command::Cancel(id))
                }
            },
            move |d, _, result| match result {
                Err(error) => {
                    if d.failed_ask(request) {
                        d.operation_error(error)
                    }
                }
                Ok(_) => {
                    d.overlay.ask.flights.remove(&request);
                }
            },
        )
    }
    fn failed_ask(&mut self, request: RequestId) -> bool {
        if self.overlay.ask.flights.remove(&request).is_none() {
            return false;
        }
        if self.overlay.ask.starting == Some(request) {
            self.overlay.ask.starting = None
        }
        self.overlay.waiting_for = None;
        self.overlay.queued.clear();
        true
    }
    fn retire_ask(&mut self, command: Command) {
        self.start(
            command,
            |_, _| {},
            |d, _, result| {
                if let Err(error) = result
                    && error != OperationError::InvalidInput
                {
                    d.operation_error(error)
                }
            },
        )
    }
}
