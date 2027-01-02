use super::*;
use openless_facade::providers::ProviderCommand;

impl Desktop {
    pub(crate) fn show_assist(&mut self, state: AssistState) {
        if !self.observe_ask(&state) {
            return;
        }
        match &state {
            AssistState::Listening {
                task: VoiceTask::Computer { .. },
                ..
            } => {
                self.overlay.computer = true;
                self.overlay.show_qa = false
            }
            AssistState::Conversation { .. }
            | AssistState::Listening {
                task: VoiceTask::Ask { .. },
                ..
            } => {
                self.overlay.show_qa = true;
                self.overlay.computer = false
            }
            AssistState::Reviewing { .. } | AssistState::Applied { .. } => {
                self.overlay.instruction.clear();
                self.overlay.show_qa = false
            }
            AssistState::AwaitingApproval(_) | AssistState::ActionCompleted { .. } => {
                self.overlay.computer = true
            }
            AssistState::Idle => {
                self.overlay.show_qa = false;
                self.overlay.computer = false
            }
            _ => {}
        }
        self.overlay.review.observe(&state);
        let previous = self.overlay.waiting_for;
        self.overlay.assist = Some(state);
        match self.overlay.assist.as_ref() {
            Some(AssistState::Conversation { session, .. }) if previous == Some(*session) => {
                self.overlay.waiting_for = None;
                if let Some(next) = self.overlay.queued.pop_front() {
                    self.send_ask(next);
                }
            }
            Some(
                AssistState::Working(_)
                | AssistState::Listening {
                    task: VoiceTask::Ask { .. },
                    ..
                },
            ) => {}
            _ => {
                self.overlay.queued.clear();
                self.overlay.waiting_for = None;
            }
        }
    }
    pub(super) fn dismiss_assist(&mut self) {
        self.release_panel();
        let command = match &self.overlay.assist {
            Some(
                AssistState::Working(session)
                | AssistState::Conversation { session, .. }
                | AssistState::Reviewing { session, .. }
                | AssistState::Listening { session, .. },
            ) => Some(AssistCommand::Cancel(*session)),
            Some(AssistState::AwaitingApproval(proposal)) => {
                Some(AssistCommand::Reject(proposal.operation))
            }
            _ => None,
        };
        if let Some(command) = command {
            self.command(Command::Assist(command))
        }
        self.overlay.assist = None;
        self.overlay.review = Default::default();
        self.overlay.show_qa = false;
        self.overlay.computer = false;
        self.overlay.instruction.clear();
    }
    pub(super) fn rewrite(&mut self) {
        let text = std::mem::take(&mut self.overlay.instruction);
        if !text.trim().is_empty() {
            self.command(Command::Assist(AssistCommand::Preview(
                SelectionTask::Rewrite(Prompt::Text(text)),
            )))
        }
    }
    pub(crate) fn preview(&self, u: &Ui) -> Option<Overlay> {
        u.dismiss(0, Self::dismiss_assist);
        let body = match self.overlay.assist.as_ref()? {
            AssistState::Reviewing { session, preview } => {
                (self.review_panel(u, *session, preview), [560., 424.])
            }
            AssistState::Applied { session, edit } => {
                let (session, edit) = (*session, *edit);
                (
                    u.row(vec![
                        u.label("capsule.selectionPolish.replaced").grow(),
                        u.button("desktop.undo", Button::Secondary, move |d| {
                            d.command(Command::Assist(AssistCommand::Restore { session, edit }))
                        }),
                        u.icon("dismiss", "common.close", "close", Self::dismiss_assist),
                    ]),
                    [356., 72.],
                )
            }
            AssistState::Listening {
                session,
                task: VoiceTask::Selection,
            } => {
                let session = *session;
                (
                    u.row(vec![
                        u.label("selectionPolishPreview.instructionLabel").grow(),
                        u.icon(
                            "stop-voice",
                            "settings.shortcuts.confirm",
                            "check",
                            move |d| d.command(Command::Assist(AssistCommand::StopVoice(session))),
                        ),
                    ]),
                    [320., 72.],
                )
            }
            AssistState::Working(_) if !self.overlay.show_qa && !self.overlay.computer => (
                u.row(vec![
                    u.label("capsule.selectionPolish.polishing").grow(),
                    u.icon("dismiss", "common.cancel", "close", Self::dismiss_assist),
                ]),
                [300., 72.],
            ),
            _ => return None,
        };
        Some(
            u.overlay(
                body.0
                    .grow()
                    .pad(12., 18.)
                    .gap(8.)
                    .fill(u.p.background)
                    .round(16.)
                    .style(|l| l.clip = true),
                body.1,
                true,
            ),
        )
    }
    fn conversation_body(&self, u: &Ui) -> Vec<Control> {
        let mut lines = vec![];
        if let Some(AssistState::Conversation { turns, .. }) = &self.overlay.assist {
            for (index, turn) in turns.iter().enumerate() {
                lines.push(
                    u.document(&turn.question)
                        .pad(10., 14.)
                        .fill(u.p.card)
                        .round(12.),
                );
                lines.push(
                    u.document(&turn.answer)
                        .line(21.)
                        .typography(|s| s.size = 13.5),
                );
                let answer = turn.answer.clone();
                let copy = answer.clone();
                let mut actions = vec![
                    u.icon(("copy", index), "common.copy", "copy", move |d| {
                        d.effects.push(Effect::Copy(copy.clone()))
                    }),
                    u.icon(("speak", index), "ledger.tts", "volume", move |d| {
                        d.command(Command::Providers(ProviderCommand::Speak {
                            text: answer.clone(),
                            voice: None,
                            language: None,
                        }))
                    }),
                ];
                for (i, hit) in turn.sources.iter().enumerate() {
                    let url = hit.source.clone();
                    actions.push(u.tap(
                        ("source", index, i),
                        &hit.title,
                        Kind::Button(Button::Ghost),
                        move |d| d.effects.push(Effect::OpenUrl(url.clone())),
                    ));
                }
                lines.push(u.row(actions).wrap())
            }
        }
        if matches!(self.overlay.assist, Some(AssistState::Working(_))) {
            lines.push(u.hint("capsule.thinking"))
        }
        let mut body = vec![u.col(lines).scroll("turns")];
        let mut attachments = vec![];
        for (i, (id, label)) in self.overlay.attachments.iter().enumerate() {
            attachments.push(u.tap(
                ("attachment", id, i),
                label,
                icon_kind("close", false, false),
                move |d| {
                    d.overlay.attachments.remove(i);
                },
            ));
        }
        if !attachments.is_empty() {
            body.push(u.row(attachments).wrap())
        }
        body.push(u.divider());
        body.push(u.row(vec![
                u.icon("attach", "qa.addAttachment", "plus", Self::pick_attachment),
                u.tap(
                    "qa.webSearch",
                    u.t("qa.webSearch"),
                    Kind::IconButton {
                        icon: "globe".into(),
                        active: self.overlay.web,
                        icon_only: false,
                        variant: Button::Ghost,
                    },
                    |d| d.overlay.web = !d.overlay.web,
                )
                .height(30.)
                .round(10.),
                u.icon("voice", "qa.voice", "mic", Self::ask_voice),
            ]));
        let prompt = u.live(
            "prompt",
            u.t("qa.composerPlaceholder"),
            u.input_kind(
                "qa.composerPlaceholder",
                &self.overlay.prompt,
                Field::Single,
            ),
            |d, event| match event {
                Intent::Edit(_, v) => d.overlay.prompt = v,
                Intent::Activate(_) => d.ask(),
                _ => {}
            },
        );
        body.push(u.row(vec![
                prompt.grow().style(|l|l.hide_label=true),
                u.icon("send", "qa.composerSend", "send", Self::ask)
                    .active_if(!self.overlay.prompt.trim().is_empty()),
            ]));
        body
    }
    pub(crate) fn load_computer(&mut self) {
        if let Some(c) = self.preferences().map(|p| p.settings.capture.clone()) {
            self.overlay.server = c.computer_server;
            self.overlay.tool = c.computer_tool;
        }
    }
    fn start_computer_voice(&mut self) {
        self.command(Command::Assist(AssistCommand::StartVoice(
            VoiceTask::Computer {
                server: self.overlay.server.clone(),
                tool: self.overlay.tool.clone(),
            },
        )));
    }
    pub(crate) fn open_computer(&mut self, _: HotkeyAction) {
        if self.overlay.show_qa {
            self.dismiss_assist()
        }
        self.load_computer();
        self.overlay.computer = true;
        self.overlay.show_qa = false;
    }
    pub(crate) fn computer_settings(&self, u: &Ui) -> Vec<Control> {
        let mut body = vec![
            u.button("settings.codingWorkspace", Button::Secondary, |d| {
                d.effects.push(Effect::Pick(Picker::Workspace))
            }),
        ];
        if let Some((id, label)) = &self.overlay.workspace {
            let workspace = *id;
            body.push(u.document(label));
            body.push(u.editor(
                "instruction",
                "settings.codingInstruction",
                &self.overlay.coding_prompt,
                Field::Multi(3),
                |d, v| d.overlay.coding_prompt = v,
            ));
            body.push(
                u.button("settings.codingRun", Button::Primary, move |d| {
                    let instruction = std::mem::take(&mut d.overlay.coding_prompt);
                    d.command(Command::Assist(AssistCommand::Propose(
                        Action::CodingAgent {
                            instruction,
                            workspace,
                        },
                    )))
                })
                .active_if(!self.overlay.coding_prompt.is_empty()),
            );
        }
        body.push(u.heading("settings.lessComputer"));
        body.push(u.field("settings.mcpServer", &self.overlay.server, |d, v| {
            d.overlay.server = v
        }));
        body.push(u.field("settings.mcpTool", &self.overlay.tool, |d, v| {
            d.overlay.tool = v
        }));
        let ready = !self.overlay.server.is_empty() && !self.overlay.tool.is_empty();
        body.push(
            u.row(vec![
                u.button("channelEditor.save", Button::Secondary, |d| {
                    let server = d.overlay.server.clone();
                    let tool = d.overlay.tool.clone();
                    d.edit_preferences(move |p| {
                        p.capture.computer_server = server;
                        p.capture.computer_tool = tool;
                    })
                })
                .active_if(ready),
                u.button(
                    "settings.shortcuts.computerVoice",
                    Button::Secondary,
                    Self::start_computer_voice,
                )
                .active_if(ready),
            ])
            .wrap(),
        );
        for (i, (name, value)) in self.overlay.arguments.iter().enumerate() {
            body.push(u.row(vec![
                    u.editor(
                        ("name", i),
                        "settings.argumentName",
                        name,
                        Field::Single,
                        move |d, v| d.overlay.arguments[i].0 = v,
                    )
                    .grow(),
                    u.editor(
                        ("value", i),
                        "settings.argumentValue",
                        value,
                        Field::Single,
                        move |d, v| d.overlay.arguments[i].1 = v,
                    )
                    .grow(),
                    u.icon(("remove", i), "common.delete", "trash", move |d| {
                        d.overlay.arguments.remove(i);
                    }),
                ]))
        }
        body.push(u.button("settings.addArgument", Button::Ghost, |d| {
            d.overlay.arguments.push(Default::default())
        }));
        body.push(
            u.button("settings.lessComputerRun", Button::Primary, |d| {
                let action = Action::Computer {
                    server: d.overlay.server.clone(),
                    tool: d.overlay.tool.clone(),
                    arguments: d.overlay.arguments.clone(),
                };
                d.command(Command::Assist(AssistCommand::Propose(action)));
            })
            .active_if(!self.overlay.server.is_empty() && !self.overlay.tool.is_empty()),
        );
        body
    }
    fn proposal(&self, u: &Ui, proposal: &ActionProposal) -> Vec<Control> {
        let mut body = match &proposal.action {
            Action::CodingAgent { instruction, .. } => vec![u.document(instruction)],
            Action::Computer {
                server,
                tool,
                arguments,
            } => {
                let mut lines = vec![u.document(server), u.document(tool)];
                for (name, value) in arguments {
                    lines.push(u.row(vec![u.document(name), u.document(value)]))
                }
                lines
            }
        };
        let operation = proposal.operation;
        let key = match proposal.risk {
            Risk::ReadOnly => "settings.riskRead",
            Risk::ModifiesState => "settings.riskEdit",
            Risk::Destructive => "settings.riskDestructive",
            Risk::Blocked => "settings.riskBlocked",
        };
        body.push(u.heading(key));
        body.push(u.footer(vec![
                u.button("common.cancel", Button::Secondary, Self::dismiss_assist),
                u.button(
                    "common.confirmAction",
                    if proposal.risk == Risk::Destructive {
                        Button::Destructive
                    } else {
                        Button::Primary
                    },
                    move |d| d.command(Command::Assist(AssistCommand::Confirm(operation))),
                )
                .active_if(proposal.risk != Risk::Blocked),
            ]));
        body
    }
    pub(crate) fn assistant(&self, u: &Ui) -> Option<Overlay> {
        if !self.overlay.show_qa && !self.overlay.computer {
            return None;
        }
        u.trap(self.ask_scope());
        u.dismiss(0, Self::dismiss_assist);
        let title = if self.overlay.computer {
            "settings.lessComputer"
        } else {
            "qa.compact.answer"
        };
        let mut body = vec![u.row(vec![
            u.heading(title).grow(),
            u.icon("close", "qa.closeTooltip", "close", Self::dismiss_assist),
        ])];
        if self.overlay.computer {
            let content = match &self.overlay.assist {
                Some(AssistState::Listening {
                    session,
                    task: VoiceTask::Computer { .. },
                }) => {
                    let session = *session;
                    vec![
                        u.label("settings.shortcuts.computerVoice"),
                        u.button("settings.shortcuts.confirm", Button::Primary, move |d| {
                            d.command(Command::Assist(AssistCommand::StopVoice(session)))
                        }),
                    ]
                }
                Some(AssistState::AwaitingApproval(proposal)) => self.proposal(u, proposal),
                Some(AssistState::ActionCompleted { output, .. }) => vec![u.document(output)],
                Some(AssistState::Working(_)) => vec![u.loading()],
                _ => self.computer_settings(u),
            };
            body.push(u.col(content).scroll("actions"))
        } else {
            body.extend(self.conversation_body(u))
        }
        Some(
            u.overlay(
                u.col(body)
                    .grow()
                    .pad(16., 16.)
                    .round(16.)
                    .fill(u.p.background),
                [480., 544.],
                true,
            ),
        )
    }
}
