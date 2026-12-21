//! Read-only personal assistant. Routing, native targets and durable history belong to hosts.

use std::sync::Arc;

use crate::ask::{
    AskCancellation, AskModel, AskModelCompletion, AskModelFactory, AskSearchStatus, AskToolCall,
    AskTurnKey, AskUsagePersistence, SearchTool,
};
pub use crate::ask_search::requires_live_search;
use crate::ask_search::{search_policy, SearchPolicy};
use crate::assistant_api::{
    AssistantActivity, AssistantContextProvider, AssistantEvent, AssistantEventSink,
    AssistantRequest, AssistantResponse, AssistantRuntime, AssistantToolStatus,
};
use crate::{BackendError, BackendErrorCode};
use futures_util::future::BoxFuture;

mod budget;
mod call;
mod prompt;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
pub mod web;

pub struct AssistantDependencies {
    pub models: Arc<dyn AskModelFactory>,
    pub context: Arc<dyn AssistantContextProvider>,
    pub search: Arc<dyn SearchTool>,
    pub usage: Option<AskUsagePersistence>,
}

pub struct PersonalAssistant {
    deps: AssistantDependencies,
}

impl PersonalAssistant {
    pub fn new(deps: AssistantDependencies) -> Self {
        Self { deps }
    }

    async fn execute(
        &self,
        mut request: AssistantRequest,
        cancellation: AskCancellation,
        events: AssistantEventSink,
    ) -> Result<AssistantResponse, BackendError> {
        let events = call::EventGuard::new(events, cancellation.clone());
        check_cancelled(&cancellation)?;
        events.emit(AssistantEvent::Activity(AssistantActivity::Thinking));
        let user_text = request.text.clone();
        let policy = search_policy(&user_text);
        let live_search_required = policy == SearchPolicy::Required;
        if live_search_required {
            let enabled = tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Err(cancelled()),
                enabled = self.deps.search.enabled() => enabled,
            };
            match enabled {
                Ok(true) => {}
                Ok(false) => {
                    let err = error(BackendErrorCode::Unsupported, "askSearchDisabled");
                    events.emit(AssistantEvent::SearchStatus {
                        tool_call_id: uuid::Uuid::new_v4(),
                        status: AskSearchStatus::Disabled,
                        error: Some(err.clone()),
                    });
                    return Err(err);
                }
                Err(err) => {
                    let search_err = error(err.code, "askSearchFailed").retryable(err.retryable);
                    events.emit(AssistantEvent::SearchStatus {
                        tool_call_id: uuid::Uuid::new_v4(),
                        status: AskSearchStatus::Error,
                        error: Some(search_err.clone()),
                    });
                    return Err(search_err);
                }
            }
        }
        let model = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err(cancelled()),
            model = self.deps.models.prepare(request.options.deep_thinking) => model?,
        };
        check_cancelled(&cancellation)?;
        let key = request.key;
        if let Some(reference) = self.deps.context.turn_reference(key, cancellation.clone()).await? {
            check_cancelled(&cancellation)?;
            request.messages.push(crate::assistant_api::AssistantMessage {
                role: crate::assistant_api::AssistantRole::User,
                text: String::new(),
                references: vec![crate::assistant_api::AssistantReference::TurnReference {
                    data: serde_json::to_value(reference).map_err(|_| error(BackendErrorCode::InvalidState, "askReferenceUnavailable"))?,
                }],
            });
        }
        let mut plan = budget::Plan::new(request, model.capabilities(), model.supports_tools())?;
        if policy == SearchPolicy::Forbidden {
            plan.restrict_to_local_tools();
        }
        let mut answer = String::new();
        let mut search_attempted = false;
        for _ in 0..24 {
            self.compact(&mut plan, model.as_ref(), &cancellation, &events)
                .await?;
            if live_search_required && !search_attempted && !model.supports_tools() {
                search_attempted = true;
                self.proactive_live_search(key, &user_text, &mut plan, &cancellation, &events)
                    .await?;
                continue;
            }
            events.emit(AssistantEvent::Activity(AssistantActivity::Thinking));
            let suppress_text = live_search_required && !search_attempted;
            let model_request = plan.request()?;
            let available = model_request.tools.available;
            let (completion, text) = call::run(
                model.as_ref(),
                model_request,
                cancellation.clone(),
                &events,
                self.deps.usage.as_ref(),
                false,
                suppress_text,
            )
            .await?;
            check_cancelled(&cancellation)?;
            match completion {
                AskModelCompletion::Complete => {
                    if live_search_required && !search_attempted {
                        search_attempted = true;
                        self.proactive_live_search(
                            key,
                            &user_text,
                            &mut plan,
                            &cancellation,
                            &events,
                        )
                        .await?;
                        continue;
                    }
                    answer.push_str(&text);
                    if text.trim().is_empty() {
                        return Err(error(BackendErrorCode::Provider, "askEmptyAnswer"));
                    }
                    return Ok(AssistantResponse { text: answer });
                }
                AskModelCompletion::ToolCall(call) => {
                    if !suppress_text {
                        answer.push_str(&text);
                    }
                    // Providers can return unadvertised calls. Check the exact
                    // tools offered for this turn before executing anything.
                    if !available.allows(&call.tool) {
                        return Err(error(BackendErrorCode::Provider, "askUnexpectedToolCall"));
                    }
                    let is_search = matches!(call.tool, AskToolCall::WebSearch { .. });
                    if is_search {
                        search_attempted = true;
                    }
                    let outcome = self
                        .run_tool(key, &call.tool, &cancellation, &events)
                        .await?;
                    if live_search_required && is_search {
                        enforce_live_search_outcome(&outcome)?;
                    }
                    plan.push_result(call, outcome.into_output())?;
                }
            }
        }
        Err(error(BackendErrorCode::Provider, "askToolLimit"))
    }

    async fn proactive_live_search(
        &self,
        key: AskTurnKey,
        user_text: &str,
        plan: &mut budget::Plan,
        cancellation: &AskCancellation,
        events: &call::EventGuard,
    ) -> Result<(), BackendError> {
        let Some(public_query) = crate::ask_search::extract_public_search_query(user_text) else {
            return Err(error(
                BackendErrorCode::InvalidArgument,
                "askSearchPrivateQueryBlocked",
            ));
        };
        let search_tool = AskToolCall::WebSearch {
            public_query: public_query.clone(),
        };
        let outcome = self
            .run_tool(key, &search_tool, cancellation, events)
            .await?;
        enforce_live_search_outcome(&outcome)?;
        plan.push_search_evidence(&public_query, outcome.into_output())?;
        Ok(())
    }

    async fn run_tool(
        &self,
        key: AskTurnKey,
        tool: &AskToolCall,
        cancellation: &AskCancellation,
        events: &call::EventGuard,
    ) -> Result<ToolRunOutcome, BackendError> {
        let id = uuid::Uuid::new_v4();
        let name = tools::name(tool).to_owned();
        let is_search = matches!(tool, AskToolCall::WebSearch { .. });
        events.emit(AssistantEvent::Tool {
            tool_call_id: id,
            name: name.clone(),
            status: AssistantToolStatus::Running,
            error: None,
        });
        let result = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(cancelled()),
            result = tokio::time::timeout(
                std::time::Duration::from_secs(25),
                tools::execute(&self.deps, key, id, tool, cancellation, events),
            ) => result.unwrap_or_else(|_| Err(error(BackendErrorCode::Provider, "askToolTimeout").retryable(true))),
        };
        if cancellation.is_cancelled()
            || result
                .as_ref()
                .is_err_and(|e| e.code == BackendErrorCode::Cancelled)
        {
            events.cancelled_tool(id, name);
            return Err(cancelled());
        }
        match result {
            Ok(result) => {
                events.emit(AssistantEvent::Tool {
                    tool_call_id: id,
                    name,
                    status: result.status,
                    error: result.error.clone(),
                });
                Ok(ToolRunOutcome::Completed(result))
            }
            Err(err) => {
                let public = error(err.code, "askToolFailed").retryable(err.retryable);
                let search_error = if err.message == "askToolTimeout" {
                    err.clone()
                } else {
                    error(err.code, "askSearchFailed").retryable(err.retryable)
                };
                if is_search {
                    events.emit(AssistantEvent::SearchStatus {
                        tool_call_id: id,
                        status: AskSearchStatus::Error,
                        error: Some(search_error.clone()),
                    });
                }
                events.emit(AssistantEvent::Tool {
                    tool_call_id: id,
                    name,
                    status: AssistantToolStatus::Failed,
                    error: Some(public.clone()),
                });
                Ok(ToolRunOutcome::Failed {
                    output: serde_json::json!({"status":"failed", "code":public.code, "reason":public.message}).to_string(),
                    error: if is_search { search_error } else { public },
                })
            }
        }
    }

    async fn compact(
        &self,
        plan: &mut budget::Plan,
        model: &dyn AskModel,
        cancellation: &AskCancellation,
        events: &call::EventGuard,
    ) -> Result<(), BackendError> {
        while let Some((selection, request)) = plan.compaction()? {
            events.emit(AssistantEvent::Activity(AssistantActivity::Compacting));
            let (completion, summary) = call::run(
                model,
                request,
                cancellation.clone(),
                events,
                self.deps.usage.as_ref(),
                true,
                true,
            )
            .await?;
            check_cancelled(cancellation)?;
            if !matches!(completion, AskModelCompletion::Complete) {
                return Err(error(BackendErrorCode::Provider, "askUnexpectedToolCall"));
            }
            plan.apply_summary(&selection, summary)?;
        }
        Ok(())
    }
}

impl AssistantRuntime for PersonalAssistant {
    fn run(
        &self,
        request: AssistantRequest,
        cancellation: AskCancellation,
        events: AssistantEventSink,
    ) -> BoxFuture<'_, Result<AssistantResponse, BackendError>> {
        Box::pin(self.execute(request, cancellation, events))
    }
}

enum ToolRunOutcome {
    Completed(tools::ResultData),
    Failed { output: String, error: BackendError },
}

impl ToolRunOutcome {
    fn into_output(self) -> String {
        match self {
            Self::Completed(result) => result.output,
            Self::Failed { output, .. } => output,
        }
    }
}

fn enforce_live_search_outcome(outcome: &ToolRunOutcome) -> Result<(), BackendError> {
    match outcome {
        ToolRunOutcome::Completed(result) => match result.search_outcome {
            Some(tools::SearchOutcomeKind::Done) | None => Ok(()),
            Some(tools::SearchOutcomeKind::Disabled) => {
                Err(error(BackendErrorCode::Unsupported, "askSearchDisabled"))
            }
            Some(tools::SearchOutcomeKind::NoResults) => {
                Err(error(BackendErrorCode::Provider, "askSearchNoResults"))
            }
            Some(tools::SearchOutcomeKind::SnippetOnly) => {
                Err(error(BackendErrorCode::Provider, "askSearchUnverified"))
            }
        },
        ToolRunOutcome::Failed { error: err, .. } => Err(err.clone()),
    }
}

fn error(code: BackendErrorCode, reason: &str) -> BackendError {
    BackendError::new(code, reason)
}

fn cancelled() -> BackendError {
    error(BackendErrorCode::Cancelled, "askCancelled")
}

fn check_cancelled(cancellation: &AskCancellation) -> Result<(), BackendError> {
    if cancellation.is_cancelled() {
        Err(cancelled())
    } else {
        Ok(())
    }
}
