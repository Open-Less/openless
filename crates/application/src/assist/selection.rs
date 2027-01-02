use super::*;
pub(super) struct BoundSelection {
    pub selection: Selection,
    pub grant: Grant,
}
impl BoundSelection {
    pub fn draft(&self) -> Result<Self, AssistError> {
        Ok(Self {
            selection: self.selection.draft()?,
            grant: self.grant.clone(),
        })
    }
}
impl Assistant<'_> {
    pub(super) async fn capture(&self, id: SessionId) -> ResultOf<BoundSelection> {
        let grant = Grant::acquire(self.core).await?;
        let selection = grant
            .watch(Selection::capture(id, &*self.core.ports.dictation.document))
            .await?
            .map_err(Document)?;
        let grant = grant.bind(self.core, selection.target()).await?;
        grant.check(self.core).await?;
        Ok(BoundSelection { selection, grant })
    }
    pub(super) async fn preview(
        &mut self,
        job: &Job,
        mut bound: BoundSelection,
        task: SelectionTask,
        mut entry: Entry,
    ) -> ResultOf {
        let selected = &mut bound.selection;
        let (revision, mut work) = selected.prepare(task, &self.voice).map_err(Fault)?;
        let AssistState::Working(session) = selected.state() else {
            return Err(InvalidInput);
        };
        self.working(session, job);
        let library = bound.grant.stage(job, self.core.library_state()).await?;
        if let ProviderWork::Generate { messages, .. } = &mut work {
            if let Some(ProviderContent::Text(source)) =
                messages.last().and_then(|m| m.content.first())
            {
                entry.row.original_text = source.clone();
            }
            if let Some(pack) = library
                .styles
                .iter()
                .find(|s| Some(s.id) == library.selection_style)
            {
                entry.row.style = Some(pack.id);
                let voice = entry.row.source == RecordSource::SelectionVoiceEdit
                    || entry.row.source == RecordSource::VoiceEdit;
                let prompt = voice
                    .then_some(pack.metadata.voice_edit_prompt.as_ref())
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .or(pack.document.selection_prompt.as_ref())
                    .cloned()
                    .unwrap_or_else(|| crate::knowledge::instruction(&pack.document));
                entry.row.pipeline.style_name = Some(pack.document.name.clone());
                if let Some(system) = messages.first_mut() {
                    system.content.push(ProviderContent::Text(prompt))
                }
            }
        }
        let grant = &bound.grant;
        let reply = job
            .wait(grant.watch(async {
                let cfg = self.core.configuration().await?;
                let response = self
                    .core
                    .infer_context(&cfg, work, None, Some(grant), |_| {})
                    .await;
                grant.check(self.core).await?;
                response.map_err(OperationError::Provider)
            }))
            .await?;
        let response = match reply {
            Ok(result) => result?,
            Err(error) => {
                self.revoke().await;
                return Err(error);
            }
        };
        let text = entry.take(response, false);
        selected.preview(revision, text.clone()).map_err(Fault)?;
        job.commit()?;
        self.publish(selected.state());
        self.selection = Some(bound);
        if entry.row.source == RecordSource::SelectionPolish
            && self
                .core
                .preferences
                .borrow()
                .as_ref()
                .is_some_and(|p| !p.capture.insertion.preview_selection)
        {
            self.mutate(job, AssistCommand::Apply { session, revision })
                .await?;
            return self.core.record(entry, text).await;
        }
        self.core
            .window(Window::SelectionPreview, WindowAction::Show)
            .await?;
        self.core.record(entry, text).await
    }
    pub(super) async fn mutate(&mut self, job: &Job, command: AssistCommand) -> ResultOf {
        let bound = self
            .selection
            .as_mut()
            .ok_or(Document(HostError::StaleReceipt))?;
        bound.grant.check(self.core).await?;
        let selected = &mut bound.selection;
        let p = &self.core.ports.dictation;
        job.commit()?;
        let result = match command {
            AssistCommand::Apply { session, revision } => {
                selected
                    .apply(job.id, session, revision, &*p.document, &*p.delivery)
                    .await
            }
            AssistCommand::Restore { session, edit } => {
                selected.restore(job.id, session, edit, &*p.delivery).await
            }
            _ => unreachable!(),
        };
        let state = selected.state();
        let hide = !matches!(state, AssistState::Reviewing { .. });
        self.publish(state);
        if hide {
            let _ = self
                .core
                .window(Window::SelectionPreview, WindowAction::Hide)
                .await;
        }
        match result.map_err(Document)? {
            DeliveryOutcome::Applied(_) => Ok(()),
            DeliveryOutcome::TargetChanged => Err(Document(HostError::StaleReceipt)),
            DeliveryOutcome::DefinitelyUnapplied | DeliveryOutcome::OutcomeUnknown => {
                Err(Document(HostError::Unavailable))
            }
        }
    }
}
