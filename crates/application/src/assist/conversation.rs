use super::*;

pub(super) struct Dialogue {
    pub conversation: Conversation,
    pub grant: Option<Grant>,
}
impl Dialogue {
    pub fn clear_context(&mut self) {
        if self.grant.take().is_some() {
            self.conversation.clear_context()
        }
    }
    pub fn state(&self) -> AssistState {
        self.conversation.state()
    }
}
impl Assistant<'_> {
    pub(super) async fn context(&self) -> Option<(String, Grant)> {
        let consent = self.core.cursor_consent()?;
        let grant = Grant::acquire(self.core).await.ok()?.with_cursor(consent);
        let selection = grant
            .watch(self.core.ports.dictation.document.selection())
            .await
            .ok()?
            .ok()?;
        if selection.text.trim().is_empty() {
            return None;
        }
        let grant = grant.bind(self.core, selection.target).await.ok()?;
        Some((selection.text, grant))
    }
    pub(super) async fn ask(
        &mut self,
        job: &Job,
        command: AssistCommand,
        mut entry: Entry,
    ) -> ResultOf {
        let AssistCommand::Ask {
            conversation: id,
            allow_web_fallback,
            ref prompt,
            ..
        } = command
        else {
            return Err(InvalidInput);
        };
        let capture = match prompt {
            Prompt::Voice(id) => Some(*id),
            _ => None,
        };
        let session = id
            .or(capture)
            .unwrap_or_else(|| SessionId(self.core.id().0 | (1 << 63)));
        if let Some(prior) = id
            && !self.conversation.as_ref().is_some_and(
                |d| matches!(d.state(),AssistState::Conversation{session,..} if session==prior),
            )
        {
            return Err(Fault(AssistError::Cancelled));
        }
        if capture.is_none() {
            self.core.jobs.begin_ask(job, session, None)?;
        }
        self.working(session, job);
        let mut dialogue = match id {
            Some(_) => self
                .conversation
                .take()
                .ok_or(Fault(AssistError::Cancelled))?,
            None => {
                self.conversation = None;
                let context = if matches!(prompt, Prompt::Voice(_)) {
                    self.voice_context.take()
                } else {
                    job.wait(self.context()).await?
                };
                let (text, grant) = context.unzip();
                Dialogue {
                    conversation: Conversation::new(session, text),
                    grant,
                }
            }
        };
        if let Some(grant) = &dialogue.grant {
            match job.wait(grant.check(self.core)).await {
                Err(reason) => {
                    if id.is_some() && !self.core.jobs.closed_ask(session) {
                        self.conversation = Some(dialogue)
                    }
                    return Err(reason);
                }
                Ok(Ok(())) if self.core.cursor_context() => {}
                _ => dialogue.clear_context(),
            }
        }
        let conversation = &mut dialogue.conversation;
        let grant = dialogue.grant.as_ref();
        let turn = async {
            let mut work = conversation
                .begin(
                    job.id,
                    command,
                    &self.voice,
                    &*self.core.ports.assistance.attachments,
                )
                .await
                .map_err(Fault)?;
            if allow_web_fallback
                && let ProviderWork::Generate { messages, .. } = &mut work
                && let Some(m) = messages.first_mut()
            {
                m.content.push(ProviderContent::Text(
                    "When external evidence is required, prefix your best answer with [search]."
                        .into(),
                ));
            }
            self.answer(job, conversation, work, &mut entry, grant)
                .await
        };
        let result = job
            .wait(async {
                match grant {
                    Some(permit) => permit.watch(turn).await?,
                    None => turn.await,
                }
            })
            .await
            .and_then(|r| r);
        if result.is_err() {
            let _ = dialogue.conversation.cancel(job.id);
        }
        if dialogue.grant.as_ref().is_some_and(Grant::expired) {
            dialogue.clear_context();
        }
        if self.core.jobs.closed_ask(session)
            || (id.is_none() && matches!(result, Err(OperationError::Cancelled)))
        {
            self.publish(AssistState::Idle);
            self.conversation = None;
        } else {
            self.publish(dialogue.state());
            self.conversation = Some(dialogue);
        }
        let (question, answer) = result?;
        entry.row.original_text = question;
        self.core.record(entry, answer).await
    }
    async fn answer(
        &self,
        job: &Job,
        conversation: &mut Conversation,
        work: ProviderWork,
        entry: &mut Entry,
        grant: Option<&Grant>,
    ) -> ResultOf<(String, String)> {
        let cfg = self.core.configuration().await?;
        let reply = self
            .core
            .infer_context(&cfg, work, None, grant, |_| {})
            .await
            .map_err(OperationError::Provider)?;
        let first = entry.take(reply, false);
        let mut answer = first.trim_start_matches("[search]").trim().to_owned();
        let settings = self
            .core
            .events
            .read(|s| s.saved.as_ref().map(|p| p.settings.desktop.search.clone()))
            .unwrap_or_default();
        if settings.service != SearchService::Off && first.starts_with("[search]") {
            let search = super::search::Search(&*self.core.ports.assistance.search, settings);
            let lookup = conversation.fallback(job.id, &search);
            let fallback = match grant {
                Some(permit) => permit.prepare(self.core, lookup).await?,
                None => lookup.await,
            }
            .map_err(Fault)?;
            if let Some(work) = fallback
                && let Ok(reply) = self
                    .core
                    .infer_context(&cfg, work, None, grant, |_| {})
                    .await
            {
                answer = entry.take(reply, false);
            }
        }
        if let Some(permit) = grant {
            permit.check(self.core).await?;
        }
        job.commit()?;
        conversation
            .complete(job.id, answer.clone())
            .map_err(Fault)?;
        let AssistState::Conversation { mut turns, .. } = conversation.state() else {
            return Err(InvalidInput);
        };
        Ok((turns.pop().ok_or(InvalidInput)?.question, answer))
    }
}
