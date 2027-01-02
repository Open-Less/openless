mod learning;
pub(crate) mod runtime;
use crate::{Core, Job, Outcome, ResultOf, facade::*, next};
use OperationError::{Conflict, InvalidInput, Unavailable};
pub(super) use learning::Offers;
use openless_dictation_contract::EditReceipt;
use openless_domain_knowledge::{Library, LibraryError};
use openless_knowledge_contract::*;
use std::sync::Arc;

fn store(e: KnowledgeStoreError) -> OperationError {
    match e {
        KnowledgeStoreError::Conflict { current } => Conflict { current },
        KnowledgeStoreError::InvalidChange | KnowledgeStoreError::NotFound => InvalidInput,
        KnowledgeStoreError::Unavailable => Unavailable,
    }
}
pub(super) fn error(e: LibraryError) -> OperationError {
    match e {
        LibraryError::Store(e) => store(e),
        LibraryError::Archive(_) => InvalidInput,
    }
}

pub(super) fn instruction(style: &StyleDocument) -> String {
    use std::fmt::Write;
    let mut prompt = runtime::output_language(style.output_language.as_ref())
        .map_or_else(String::new, |v| format!("{v}\n"));
    prompt.push_str(style.instruction.replace("{{HOTWORDS}}", "").trim());
    for example in &style.examples {
        let _ = write!(
            prompt,
            "\nInput: {}\nOutput: {}",
            example.input, example.output
        );
    }
    prompt
}
impl Core {
    pub fn library(&self) -> Library<'_> {
        Library::new(&*self.ports.storage.knowledge)
    }
    pub async fn library_state(&self) -> ResultOf<KnowledgeState> {
        self.ports.storage.knowledge.load().await.map_err(store)
    }
    pub async fn pack(&self, id: StyleId) -> ResultOf<StylePack> {
        self.library_state()
            .await?
            .styles
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(InvalidInput)
    }
    pub async fn knowledge(&self, job: &Job, command: KnowledgeCommand) -> Outcome {
        use KnowledgeCommand::*;
        let library = self.library();
        if matches!(command, ClearExpression) {
            let store_port = &self.ports.storage.knowledge;
            let current = job
                .wait(store_port.expression_profile())
                .await?
                .map_err(store)?;
            job.commit()?;
            self.edit_observation.send_replace(());
            self.expression_changed.send_replace(());
            store_port
                .save_expression(current.revision, vec![])
                .await
                .map_err(store)?;
            self.expression_changed.send_replace(());
            self.changed(Feature::Knowledge);
            return Ok(OperationOutput::Completed);
        }
        if let ExportStyle(id) = command {
            let pack = self.pack(id).await?;
            return self
                .ports
                .exchange
                .styles
                .encode_pack(&pack.document, &pack.metadata)
                .map(OperationOutput::ExportedStyle)
                .map_err(|_| InvalidInput);
        }
        job.commit()?;
        match command {
            ExportStyle(_) => unreachable!(),
            LearnEdit {
                record,
                expected_revision,
                corrected,
            } => {
                let row = self
                    .ports
                    .storage
                    .history
                    .read(record)
                    .await
                    .map_err(OperationError::History)?
                    .ok_or(InvalidInput)?;
                if row.revision != expected_revision {
                    return Err(OperationError::Conflict {
                        current: row.revision,
                    });
                }
                let options = self.learning_options().ok_or(Unavailable)?;
                if options.expression {
                    self.learn_expression(row.id, &row.final_text, &corrected)
                        .await?;
                }
                if !options.vocabulary {
                    return Ok(OperationOutput::Completed);
                }
                let revision = self.library_state().await?.revision;
                let cursor = edit_cursor(&row.final_text, &corrected);
                library
                    .phrase_limit(options.settings.max_phrase_chars)
                    .observe_for(
                        revision,
                        Some(record),
                        &row.final_text,
                        &corrected,
                        cursor,
                        None,
                    )
                    .await
            }
            ImportVocabulary { .. } | SavePresetTerms { .. } => library.terms(command).await,
            ImportArchive {
                expected_revision,
                bytes,
            } => {
                let mut bundle = self
                    .ports
                    .exchange
                    .styles
                    .decode_pack(&bytes)
                    .map_err(|_| InvalidInput)?;
                bundle.metadata.updated_at = Some(self.ports.lifecycle.clock.wall_time());
                library.import_bundle(expected_revision, bundle).await
            }
            ImportStyle {
                expected_revision,
                document,
            } => library.import_document(expected_revision, document).await,
            ReviewSuggestion {
                expected_revision,
                suggestion,
                accept,
            } => Ok(self
                .review_suggestion(expected_revision, suggestion, accept)
                .await?),
            ClearExpression => unreachable!(),
            Update(mut c) => {
                for change in &mut c.changes {
                    if let KnowledgeChange::SaveStyle(pack) = change {
                        pack.metadata.updated_at = Some(self.ports.lifecycle.clock.wall_time());
                    }
                }
                library.update(c).await
            }
        }
        .map_err(error)?;
        self.changed(Feature::Knowledge);
        Ok(OperationOutput::Completed)
    }
}

fn edit_cursor(before: &str, after: &str) -> usize {
    let suffix = before
        .chars()
        .rev()
        .zip(after.chars().rev())
        .take_while(|(a, b)| a == b)
        .count();
    after.chars().count() - suffix
}

pub(super) fn mode_name(mode: StyleMode) -> String {
    match mode {
        StyleMode::Raw => "raw",
        StyleMode::Light => "light",
        StyleMode::Structured => "structured",
        StyleMode::Formal => "formal",
    }
    .into()
}
