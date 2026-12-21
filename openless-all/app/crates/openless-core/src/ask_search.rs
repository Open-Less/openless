//! Standalone Ask search: scoped public tool queries and bounded reads.

use crate::web_search::{self, PageReadError, RequestPolicy, SearchProvider, WebSearchConfig};
use crate::{CancellationToken, CredentialStore};
use chrono::{SecondsFormat, Utc};
use futures_util::future::{join_all, BoxFuture};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

pub const MAX_PUBLIC_QUERY_CHARS: usize = 400;
const SEARCH_DEADLINE: Duration = Duration::from_secs(15);
const MAX_PAGE_READS: usize = 3;
const MAX_SOURCE_URL_BYTES: usize = 4096;

/// Deterministic guard deciding whether an `auto` web-search turn must perform
/// real live search (explicit search instructions or clearly realtime/time-sensitive
/// queries), rather than allowing an unverified model-only answer.
///
/// Explicit instructions NOT to search the web always take precedence.
pub fn requires_live_search(query: &str) -> bool {
    let normalized = query.trim().to_lowercase().replace('’', "'");
    if normalized.is_empty() {
        return false;
    }

    const NEGATED_SEARCH_CUES: &[&str] = &[
        "不要联网", "别联网", "不联网", "无需联网", "不用联网", "不需要联网", "禁止联网", "请勿联网",
        "不要上网", "别上网", "不要搜索", "不用搜索", "无需搜索",
        "don't search", "do not search", "without searching", "without web search",
        "no web search", "no online search", "don't browse", "do not browse",
        "don't google", "do not google", "offline only",
    ];
    if NEGATED_SEARCH_CUES.iter().any(|cue| normalized.contains(cue)) {
        return false;
    }

    const EXPLICIT_CUES: &[&str] = &[
        "联网", "上网查", "上网搜", "网上查", "网上搜", "搜索一下", "查一下最新",
        "帮我搜", "在线搜索", "网页搜索", "全网搜索",
        "search online", "web search", "search the web", "look up online", "search google",
    ];
    if EXPLICIT_CUES.iter().any(|cue| normalized.contains(cue)) {
        return true;
    }
    if normalized.starts_with("google ")
        || normalized.contains("please google ")
        || normalized.contains("can you google ")
        || normalized.contains("could you google ")
        || normalized.contains("help me google ")
    {
        return true;
    }

    const REALTIME_CUES: &[&str] = &[
        "今天的新闻", "今日新闻", "今天新闻", "今天天气", "今天的天气", "今日天气",
        "最新新闻", "最新消息", "热点新闻", "实时新闻", "实时汇率", "今天汇率", "今日汇率",
        "最新汇率", "最新股价", "实时股价", "今天股价", "今日股价", "实时比分", "最新比分",
        "today's news", "todays news", "news today", "latest news", "breaking news", "current news",
        "current weather", "weather today", "today's weather", "todays weather",
        "live score", "live scores", "exchange rate today", "current exchange rate",
        "live exchange rate", "stock price today", "current stock price", "latest stock price",
    ];
    REALTIME_CUES.iter().any(|cue| normalized.contains(cue))
}

/// Clean a user question into a safe, bounded public search query.
pub fn clean_search_query(query: &str) -> String {
    let collapsed = query
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut stripped = trimmed;
    const PREFIXES: &[&str] = &[
        "请帮我联网搜索一下", "请帮我联网查一下", "请帮我联网查", "请联网搜索一下",
        "请联网查一下", "请联网搜索", "请联网查", "帮我联网搜索一下", "帮我联网查一下",
        "帮我联网查", "联网搜索一下", "联网查一下", "联网搜索", "联网查",
        "请上网查一下", "请上网查", "上网查一下", "上网查", "上网搜一下", "上网搜",
        "网上查一下", "网上查", "网上搜一下", "网上搜", "帮我搜一下", "帮我搜", "搜索一下",
    ];
    for prefix in PREFIXES {
        if let Some(rest) = stripped.strip_prefix(prefix) {
            let rest = rest.trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, '：' | ':' | '，' | ',')
            });
            if !rest.is_empty() {
                stripped = rest;
                break;
            }
        }
    }

    let lower = stripped.to_lowercase();
    const EN_PREFIXES: &[&str] = &[
        "please search online for ", "please search the web for ", "please look up online ",
        "please google ", "search online for ", "search the web for ", "web search for ",
        "look up online ", "search online ", "web search ", "google ",
    ];
    for prefix in EN_PREFIXES {
        if lower.starts_with(prefix) && stripped.len() > prefix.len() {
            let candidate = stripped[prefix.len()..].trim();
            if !candidate.is_empty() {
                stripped = candidate;
                break;
            }
        }
    }

    stripped.chars().take(MAX_PUBLIC_QUERY_CHARS).collect()
}

fn contains_private_or_sensitive_material(text: &str) -> bool {
    let lower = text.to_lowercase();
    const SENSITIVE_TERMS: &[&str] = &[
        "token", "password", "passwd", "secret", "api_key", "api key", "apikey",
        "access_key", "access key", "private_key", "private key", "credential",
        "authorization", "bearer ", "cookie", "session_id", "ssn", "my account", "my email",
        "密码", "口令", "令牌", "密钥", "秘钥", "私钥", "账号", "账户", "卡号", "身份证",
        "手机号", "验证码",
    ];
    if SENSITIVE_TERMS.iter().any(|term| lower.contains(term)) {
        return true;
    }
    for raw_word in text.split_whitespace() {
        let word = raw_word.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '(' | ')' | '[' | ']'));
        if word.contains('@') && word.split('@').count() == 2 {
            let mut parts = word.split('@');
            if parts.next().is_some_and(|u| !u.is_empty())
                && parts.next().is_some_and(|d| d.contains('.'))
            {
                return true;
            }
        }
        let lower_word = word.to_ascii_lowercase();
        if [
            "sk-", "pk-", "rk-", "ghp_", "gho_", "ghu_", "ghs_", "xoxb-", "xoxp-", "aiza", "akia",
        ]
        .iter()
        .any(|prefix| lower_word.starts_with(prefix) && word.len() >= 10)
        {
            return true;
        }
        if word.len() >= 8
            && word.contains('_')
            && word.chars().any(|c| c.is_ascii_digit())
            && word
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            return true;
        }
    }
    false
}

fn split_clauses(text: &str) -> Vec<&str> {
    let mut clauses = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        let next = i + ch.len_utf8();
        let boundary = matches!(ch, '\n' | '。' | '！' | '？' | '；' | ';')
            || (matches!(ch, '.' | '!' | '?')
                && (next == bytes.len() || text[next..].starts_with(char::is_whitespace)));
        if boundary {
            let slice = text[start..next].trim();
            if !slice.is_empty() {
                clauses.push(slice);
            }
            start = next;
        }
        i = next;
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        clauses.push(tail);
    }
    clauses
}

/// Extract a strictly public-topic search query for proactive fallback search.
/// Drops any clause carrying private/sensitive tokens or identifiers; returns
/// `None` if no safe public topic remains.
pub fn extract_public_search_query(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !contains_private_or_sensitive_material(trimmed) {
        let cleaned = clean_search_query(trimmed);
        return (!cleaned.is_empty()).then_some(cleaned);
    }
    let safe_clauses: Vec<&str> = split_clauses(trimmed)
        .into_iter()
        .filter(|clause| !contains_private_or_sensitive_material(clause))
        .collect();
    if safe_clauses.is_empty() {
        return None;
    }
    let preferred: Vec<&str> = safe_clauses
        .iter()
        .copied()
        .filter(|clause| requires_live_search(clause))
        .collect();
    let chosen = if preferred.is_empty() {
        safe_clauses.join(" ")
    } else {
        preferred.join(" ")
    };
    let cleaned = clean_search_query(&chosen);
    if cleaned.is_empty() || contains_private_or_sensitive_material(&cleaned) {
        None
    } else {
        Some(cleaned)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PublicQueryError {
    #[error("The public search query is empty")]
    Empty,
    #[error("Public search query exceeds 400 characters")]
    TooLong,
}

pub struct SearchTurn {
    conversation_id: Uuid,
    turn_id: Uuid,
    query: Option<String>,
}

impl SearchTurn {
    pub fn new(
        conversation_id: Uuid,
        turn_id: Uuid,
        enabled: bool,
        public_query: Option<&str>,
    ) -> Result<Self, PublicQueryError> {
        let query = if let Some(raw) = public_query.filter(|_| enabled) {
            let query = raw.trim();
            if query.is_empty() {
                return Err(PublicQueryError::Empty);
            }
            if query.chars().count() > MAX_PUBLIC_QUERY_CHARS || query.chars().any(char::is_control) {
                return Err(PublicQueryError::TooLong);
            }
            Some(query.to_owned())
        } else {
            None
        };
        Ok(Self {
            conversation_id,
            turn_id,
            query,
        })
    }

    pub fn take_attempt(&mut self, tool_call_id: Uuid) -> Option<SearchAttempt> {
        Some(SearchAttempt {
            scope: SearchScope {
                conversation_id: self.conversation_id,
                turn_id: self.turn_id,
                tool_call_id,
            },
            public_query: self.query.take()?,
        })
    }
}

/// A single-use capability. The tool consumer cannot replace the approved query.
pub struct SearchAttempt {
    scope: SearchScope,
    public_query: String,
}

impl SearchAttempt {
    pub fn scope(&self) -> SearchScope {
        self.scope
    }

    pub fn public_query(&self) -> &str {
        &self.public_query
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchScope {
    pub conversation_id: Uuid,
    pub turn_id: Uuid,
    pub tool_call_id: Uuid,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchStatus {
    #[default]
    Idle,
    Searching,
    Reading,
    Done,
    NoResults,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadStatus {
    NotAttempted,
    Reading,
    Read,
    NotRelevant,
    Blocked,
    Failed,
    Cancelled,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSource {
    pub source_id: Uuid,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,
    pub read_status: ReadStatus,
}

impl SearchSource {
    pub fn browser_url(&self) -> Option<url::Url> {
        let url = url::Url::parse(&self.url).ok()?;
        (matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none())
        .then_some(url)
    }
}

pub struct SearchProgress {
    pub scope: SearchScope,
    pub update: SearchUpdate,
}

pub enum SearchUpdate {
    Status(SearchStatus),
    Source(SearchSource),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchErrorCode {
    Configuration,
    Provider,
    Timeout,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchError {
    pub code: SearchErrorCode,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchEvidence {
    pub source: SearchSource,
    pub retrieved_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
}

pub struct SearchOutcome {
    pub status: SearchStatus,
    pub error: Option<SearchError>,
    pub sources: Vec<SearchSource>,
    pub evidence: Vec<SearchEvidence>,
}

pub trait SearchTool: Send + Sync {
    fn search<'a>(
        &'a self,
        attempt: SearchAttempt,
        cancel: CancellationToken,
        on_progress: &'a (dyn Fn(SearchProgress) + Sync),
    ) -> BoxFuture<'a, SearchOutcome>;
}

pub struct WebSearchTool {
    credentials: Arc<dyn CredentialStore>,
}

impl WebSearchTool {
    pub fn new(credentials: Arc<dyn CredentialStore>) -> Self {
        Self { credentials }
    }
}

impl SearchTool for WebSearchTool {
    fn search<'a>(
        &'a self,
        attempt: SearchAttempt,
        cancel: CancellationToken,
        on_progress: &'a (dyn Fn(SearchProgress) + Sync),
    ) -> BoxFuture<'a, SearchOutcome> {
        Box::pin(async move {
            let run = SearchRun {
                attempt,
                cancel,
                on_progress,
                state: Mutex::default(),
            };
            let disposition = tokio::select! {
                biased;
                _ = run.cancel.cancelled() => Ok(SearchStatus::Cancelled),
                result = tokio::time::timeout(SEARCH_DEADLINE, run.execute(self.credentials.as_ref())) => {
                    result.unwrap_or_else(|_| Err(SearchError {
                        code: SearchErrorCode::Timeout,
                        message: "Web Search timed out".into(),
                    }))
                }
            };
            run.finish(disposition)
        })
    }
}

#[derive(Default)]
struct RunState {
    status: SearchStatus,
    evidence: Vec<SearchEvidence>,
}

struct SearchRun<'a> {
    attempt: SearchAttempt,
    cancel: CancellationToken,
    on_progress: &'a (dyn Fn(SearchProgress) + Sync),
    state: Mutex<RunState>,
}

impl SearchRun<'_> {
    fn emit(&self, update: SearchUpdate) {
        (self.on_progress)(SearchProgress {
            scope: self.attempt.scope,
            update,
        });
    }

    fn set_status(&self, status: SearchStatus) {
        let previous = std::mem::replace(&mut self.state.lock().status, status);
        if previous != status {
            self.emit(SearchUpdate::Status(status));
        }
    }

    async fn execute(
        &self,
        credentials: &dyn CredentialStore,
    ) -> Result<SearchStatus, SearchError> {
        let config = WebSearchConfig::load(credentials)
            .await
            .map_err(|_| SearchError {
                code: SearchErrorCode::Configuration,
                message: "Could not load Web Search configuration".into(),
            })?;
        match config.provider {
            SearchProvider::Off => return Ok(SearchStatus::Idle),
            SearchProvider::Tavily | SearchProvider::Brave if config.api_key.trim().is_empty() => {
                return Err(SearchError {
                    code: SearchErrorCode::Configuration,
                    message: "The configured Web Search provider needs an API key".into(),
                });
            }
            SearchProvider::Searxng if config.endpoint.trim().is_empty() => {
                return Err(SearchError {
                    code: SearchErrorCode::Configuration,
                    message: "The configured Web Search provider needs a SearXNG endpoint".into(),
                });
            }
            _ => {}
        }
        let results = web_search::query_sources(
            &config,
            self.attempt.public_query(),
            RequestPolicy::Ask,
            || {
                if self.cancel.is_cancelled() {
                    return false;
                }
                self.set_status(SearchStatus::Searching);
                !self.cancel.is_cancelled()
            },
        )
        .await
        .map_err(|message| SearchError {
            code: SearchErrorCode::Provider,
            message,
        })?;
        let retrieved_at = timestamp();
        let mut pages = Vec::new();
        for result in results {
            if self.cancel.is_cancelled() {
                break;
            }
            if result.url.len() > MAX_SOURCE_URL_BYTES {
                continue;
            }
            let source = SearchSource {
                source_id: Uuid::new_v4(),
                url: result.url,
                title: result.title,
                providers: result.providers,
                snippet: (!result.snippet.trim().is_empty()).then_some(result.snippet),
                read_status: ReadStatus::NotAttempted,
            };
            let mut state = self.state.lock();
            if state
                .evidence
                .iter()
                .any(|item| item.source.url == source.url)
            {
                continue;
            }
            if pages.len() < MAX_PAGE_READS {
                pages.push((state.evidence.len(), source.url.clone()));
            }
            state.evidence.push(SearchEvidence {
                source: source.clone(),
                retrieved_at: retrieved_at.clone(),
                excerpt: None,
            });
            drop(state);
            self.emit(SearchUpdate::Source(source));
        }
        if pages.is_empty() {
            return Ok(SearchStatus::NoResults);
        }
        join_all(pages.into_iter().map(|(index, url)| self.read(index, url))).await;
        Ok(if self.state.lock().evidence.iter().any(|entry| usable_evidence(entry, self.attempt.public_query())) {
            SearchStatus::Done
        } else {
            SearchStatus::NoResults
        })
    }

    async fn read(&self, index: usize, url: String) {
        if self.cancel.is_cancelled() {
            return;
        }
        let result = web_search::fetch_public_page(&url, RequestPolicy::Ask, || {
            if self.cancel.is_cancelled() {
                return false;
            }
            self.set_status(SearchStatus::Reading);
            self.update_read(index, ReadStatus::Reading, None);
            !self.cancel.is_cancelled()
        })
        .await;
        if self.cancel.is_cancelled() {
            return;
        }
        match result {
            Ok(excerpt) => {
                let relevant = {
                    let state = self.state.lock();
                    relevant_title(&state.evidence[index].source.title, self.attempt.public_query())
                        && !excerpt.trim().is_empty()
                };
                if relevant {
                    self.update_read(index, ReadStatus::Read, Some(excerpt));
                } else {
                    self.update_read(index, ReadStatus::NotRelevant, None);
                }
            }
            Err(PageReadError::Blocked) => self.update_read(index, ReadStatus::Blocked, None),
            _ => self.update_read(index, ReadStatus::Failed, None),
        }
    }

    fn update_read(&self, index: usize, status: ReadStatus, excerpt: Option<String>) {
        let mut state = self.state.lock();
        let item = &mut state.evidence[index];
        item.source.read_status = status;
        if excerpt.is_some() {
            item.retrieved_at = timestamp();
            item.excerpt = excerpt;
        }
        let source = item.source.clone();
        drop(state);
        self.emit(SearchUpdate::Source(source));
    }

    fn finish(self, disposition: Result<SearchStatus, SearchError>) -> SearchOutcome {
        let (status, error) = if self.cancel.is_cancelled() {
            (SearchStatus::Cancelled, None)
        } else {
            match disposition {
                Ok(status) => (status, None),
                Err(error) => (SearchStatus::Error, Some(error)),
            }
        };
        let unfinished_status = if status == SearchStatus::Cancelled {
            ReadStatus::Cancelled
        } else {
            ReadStatus::Failed
        };
        let unfinished: Vec<_> = self
            .state
            .lock()
            .evidence
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (item.source.read_status == ReadStatus::Reading).then_some(index)
            })
            .collect();
        for index in unfinished {
            self.update_read(index, unfinished_status, None);
        }
        self.set_status(status);
        let evidence = self.state.into_inner().evidence;
        let sources = evidence.iter().map(|item| item.source.clone()).collect();
        SearchOutcome {
            status,
            error,
            sources,
            evidence: if status == SearchStatus::Cancelled {
                Vec::new()
            } else {
                evidence
            },
        }
    }
}

fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

impl crate::ask::SearchTool for WebSearchTool {
    fn enabled(&self) -> BoxFuture<'_, Result<bool, crate::BackendError>> {
        Box::pin(async move {
            WebSearchConfig::load(self.credentials.as_ref())
                .await
                .map(|config| config.provider != SearchProvider::Off)
        })
    }

    fn search(
        &self,
        request: crate::ask::AskSearchRequest,
        cancellation: crate::ask::AskCancellation,
        progress: crate::ask::AskToolSink,
    ) -> BoxFuture<'_, Result<crate::ask::AskSearchResult, crate::BackendError>> {
        use crate::ask::{
            AskReadStatus, AskSearchResult, AskSearchStatus, AskSource, AskToolProgress,
        };
        use crate::{BackendError, BackendErrorCode};

        Box::pin(async move {
            let key = request.key;
            let attempt = SearchTurn::new(
                key.conversation_id,
                key.turn_id,
                true,
                Some(&request.public_query),
            )
            .map_err(|error| {
                BackendError::new(BackendErrorCode::InvalidArgument, error.to_string())
            })?
            .take_attempt(key.tool_call_id);
            let Some(attempt) = attempt else {
                return Ok(AskSearchResult::Disabled);
            };
            let cancel = CancellationToken::new();
            let notify = |update: SearchProgress| {
                let scope = update.scope;
                if cancellation.is_cancelled()
                    || scope.conversation_id != key.conversation_id
                    || scope.turn_id != key.turn_id
                    || scope.tool_call_id != key.tool_call_id
                {
                    return;
                }
                progress(match update.update {
                    SearchUpdate::Status(SearchStatus::Searching) => {
                        AskToolProgress::Status(AskSearchStatus::Searching)
                    }
                    SearchUpdate::Status(SearchStatus::Reading) => {
                        AskToolProgress::Status(AskSearchStatus::Reading)
                    }
                    SearchUpdate::Status(_) => return,
                    SearchUpdate::Source(source) => AskToolProgress::Source(AskSource {
                        source_id: source.source_id.to_string(),
                        url: source.url,
                        title: source.title,
                        providers: source.providers,
                        snippet: source.snippet,
                        read_status: match source.read_status {
                            ReadStatus::NotAttempted => AskReadStatus::Discovered,
                            ReadStatus::Reading => AskReadStatus::Reading,
                            ReadStatus::Read => AskReadStatus::Read,
                            ReadStatus::NotRelevant => AskReadStatus::NotRelevant,
                            ReadStatus::Blocked => AskReadStatus::Blocked,
                            ReadStatus::Failed => AskReadStatus::Error,
                            ReadStatus::Cancelled => AskReadStatus::Cancelled,
                        },
                    }),
                });
            };
            let outcome = tokio::select! {
                biased;
                _ = cancellation.cancelled() => {
                    cancel.cancel();
                    return Err(BackendError::new(BackendErrorCode::Cancelled, "Search cancelled"));
                }
                outcome = SearchTool::search(self, attempt, cancel.clone(), &notify) => outcome,
            };
            match outcome.status {
                SearchStatus::Idle => Ok(AskSearchResult::Disabled),
                SearchStatus::NoResults => Ok(if outcome.sources.iter().any(|source| source.snippet.is_some()) {
                    AskSearchResult::SnippetOnly
                } else {
                    AskSearchResult::NoResults
                }),
                SearchStatus::Cancelled => Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Search cancelled",
                )),
                SearchStatus::Done => {
                    let evidence = outcome.evidence.into_iter()
                        .filter(|entry| usable_evidence(entry, &request.public_query))
                        .collect();
                    let evidence = budgeted_evidence(evidence, request.evidence_token_budget);
                    if evidence.is_empty() || evidence == "[]" {
                        Ok(AskSearchResult::NoResults)
                    } else {
                        Ok(AskSearchResult::Done { evidence })
                    }
                }
                _ => Err(BackendError::new(
                    BackendErrorCode::Provider,
                    outcome
                        .error
                        .map_or_else(|| "Web search failed".into(), |error| error.message),
                )),
            }
        })
    }
}

fn usable_evidence(entry: &SearchEvidence, query: &str) -> bool {
    if entry.source.read_status != ReadStatus::Read
        || entry.excerpt.as_ref().is_none_or(|excerpt| excerpt.trim().is_empty())
    {
        return false;
    }
    relevant_title(&entry.source.title, query)
}

fn relevant_title(title: &str, query: &str) -> bool {
    let title = title.to_lowercase();
    let query = query.to_lowercase();
    let about_tools = ["web search settings", "enable web search", "怎么开启搜索", "如何启用搜索", "如何开通搜索"];
    !about_tools.iter().any(|cue| title.contains(cue))
        || about_tools.iter().any(|cue| query.contains(cue))
}

fn budgeted_evidence(entries: Vec<SearchEvidence>, budget: usize) -> String {
    let mut included = Vec::new();
    for mut entry in entries {
        if let Some(text) = &mut entry.excerpt {
            *text = text.chars().take(420).collect();
        }
        if let Some(text) = &mut entry.source.snippet {
            *text = text.chars().take(220).collect();
        }
        included.push(entry);
        let encoded = serde_json::to_string(&included).unwrap_or_default();
        if serde_json::json!({"webEvidence": encoded})
            .to_string()
            .len()
            > budget
        {
            included.pop();
        }
    }
    if included.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&included).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CredentialKey, CredentialNamespace, InMemoryCredentialStore, SecretValue};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn turn(enabled: bool, query: Option<&str>) -> SearchTurn {
        SearchTurn::new(Uuid::new_v4(), Uuid::new_v4(), enabled, query).unwrap()
    }

    fn attempt() -> SearchAttempt {
        turn(true, Some("Madrid weather"))
            .take_attempt(Uuid::new_v4())
            .unwrap()
    }

    fn tool(config: &WebSearchConfig) -> WebSearchTool {
        let key = CredentialKey::new(
            CredentialNamespace::Application,
            None,
            web_search::CONFIG_ACCOUNT,
        )
        .unwrap();
        let secret = SecretValue::new(serde_json::to_string(config).unwrap());
        WebSearchTool::new(Arc::new(
            InMemoryCredentialStore::default().with_secret(key, secret),
        ))
    }

    #[test]
    fn only_one_explicit_query_is_available_per_turn() {
        assert!(turn(false, Some("Madrid weather"))
            .take_attempt(Uuid::new_v4())
            .is_none());
        assert!(turn(true, None).take_attempt(Uuid::new_v4()).is_none());
        let mut approved = turn(true, Some("  Madrid weather "));
        assert_eq!(
            approved
                .take_attempt(Uuid::new_v4())
                .unwrap()
                .public_query(),
            "Madrid weather"
        );
        assert!(approved.take_attempt(Uuid::new_v4()).is_none());
        assert!(matches!(
            SearchTurn::new(
                Uuid::new_v4(),
                Uuid::new_v4(),
                true,
                Some(&"雨".repeat(401))
            ),
            Err(PublicQueryError::TooLong)
        ));
    }

    #[tokio::test]
    async fn global_off_does_not_start_search() {
        let outcome = tool(&WebSearchConfig {
            provider: SearchProvider::Off,
            ..Default::default()
        })
        .search(attempt(), CancellationToken::new(), &|_| {
            panic!("unexpected progress")
        })
        .await;
        assert_eq!(outcome.status, SearchStatus::Idle);
    }

    #[tokio::test]
    async fn source_discovery_does_not_claim_blocked_reads_or_expose_page_bodies() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!(
            "http://{}/search?ignored=yes",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 8192];
            let count = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..count]);
            assert!(request.starts_with("GET /search?q=Madrid+weather&format=json "));
            assert!(!request.contains("not-for-searxng"));
            let body = r#"{"results":[{"title":"Result","url":"http://127.0.0.1/","content":"provider snippet"},{"url":"javascript:alert(1)"}]}"#;
            socket.write_all(format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ).as_bytes()).await.unwrap();
        });
        let progress = Mutex::new(Vec::new());
        let outcome = tool(&WebSearchConfig {
            provider: SearchProvider::Searxng,
            endpoint,
            api_key: "not-for-searxng".into(),
        })
        .search(attempt(), CancellationToken::new(), &|event| {
            progress.lock().push(event.update)
        })
        .await;
        server.await.unwrap();
        assert!(matches!(
            progress.into_inner().as_slice(),
            [
                SearchUpdate::Status(SearchStatus::Searching),
                SearchUpdate::Source(SearchSource {
                    read_status: ReadStatus::NotAttempted,
                    ..
                }),
                SearchUpdate::Source(SearchSource {
                    read_status: ReadStatus::Blocked,
                    ..
                }),
                SearchUpdate::Status(SearchStatus::NoResults),
            ]
        ));
        assert_eq!(
            outcome.sources[0].snippet.as_deref(),
            Some("provider snippet")
        );
        assert!(outcome.evidence[0].excerpt.is_none());
    }

    #[tokio::test]
    async fn cancellation_drops_a_request_waiting_for_its_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/search", listener.local_addr().unwrap());
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 8192];
            assert_ne!(socket.read(&mut buffer).await.unwrap(), 0);
            server_cancel.cancel();
            assert_eq!(socket.read(&mut buffer).await.unwrap(), 0);
        });
        let progress = Mutex::new(Vec::new());
        let outcome = tokio::time::timeout(Duration::from_secs(2), async {
            let outcome = tool(&WebSearchConfig {
                provider: SearchProvider::Searxng,
                endpoint,
                api_key: String::new(),
            })
            .search(attempt(), cancel, &|event| {
                progress.lock().push(event.update)
            })
            .await;
            server.await.unwrap();
            outcome
        })
        .await
        .unwrap();
        assert_eq!(outcome.status, SearchStatus::Cancelled);
        assert!(matches!(
            progress.into_inner().as_slice(),
            [
                SearchUpdate::Status(SearchStatus::Searching),
                SearchUpdate::Status(SearchStatus::Cancelled),
            ]
        ));
    }

    #[test]
    fn requires_live_search_matches_explicit_realtime_and_honors_negations() {
        for must_search in [
            "请联网查今天的新闻",
            "联网搜索 Rust 最新版本",
            "今天天气怎么样",
            "实时汇率美元兑人民币",
            "Please search online for Rust releases",
            "What is today's news?",
            "What is today’s news?",
            "google Rust 1.85 release notes",
        ] {
            assert!(
                requires_live_search(must_search),
                "expected requires_live_search=true for: {must_search}"
            );
        }

        for no_search in [
            "",
            "   ",
            "什么是 RAG？",
            "Rust 的所有权机制是什么",
            "Explain TCP handshake",
            "What is Google Cloud?",
            // Explicit prohibitions must override substring matches
            "不要联网，直接解释 Rust 的所有权",
            "不用联网，讲讲今天的天气概念",
            "Please do not search the web, just explain today's news format",
            "Don't search online; answer offline only",
        ] {
            assert!(
                !requires_live_search(no_search),
                "expected requires_live_search=false for: {no_search}"
            );
        }
    }

    #[test]
    fn extract_public_search_query_strips_private_clauses_and_blocks_secrets() {
        assert_eq!(
            extract_public_search_query("请联网查今天的新闻").as_deref(),
            Some("今天的新闻")
        );
        assert_eq!(
            extract_public_search_query(
                "My account token is PRIVATE_TOKEN_123. What is today's news?"
            )
            .as_deref(),
            Some("What is today's news?")
        );
        assert_eq!(
            extract_public_search_query("我的密码是 123456。今天天气怎么样？").as_deref(),
            Some("今天天气怎么样？")
        );
        assert_eq!(
            extract_public_search_query("请联网查我的 API key sk-1234567890abcdef"),
            None
        );
        assert_eq!(
            extract_public_search_query("Search online for user@example.com secret token"),
            None
        );
    }
}
