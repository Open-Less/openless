//! Cursor context, mixed Chinese-English protection and association entry
//! (plan §4.1, §6.1, §6.2, §9, §10).
//!
//! This module implements three bounded, zero-dependency contracts:
//!
//! * [`CursorContext`] parses the bounded text before the cursor into the
//!   previous word / active ASCII prefix and detects the plan §6.2
//!   conservative modes (URL, email, version, command line, path and
//!   privacy-protected fields);
//! * [`mixed_script_verdict`] / [`apply_mixed_script_protection`] enforce the
//!   §6.2 mixed-script rules: a legal Chinese full-pinyin input is not pushed
//!   off the first slot by a short English word, complete English entities
//!   (`docker`, `react`, `OpenAI`) keep complete-fragment recall with their
//!   candidate-owned case and spacing, and meaningless English fragments are
//!   rejected inside Chinese context;
//! * [`CursorContext::association_entry`] is the gated association-recall entry
//!   point (plan §9 [`crate::learning`] association namespace), and
//!   [`VoiceCommitCoordinator`] is the §10 voice/text shared commit protocol:
//!   `Idle -> Recording -> Recognizing -> DraftAvailable -> Polishing ->
//!   CommitPending -> Committed / Failed`, retaining the last stable draft on
//!   network failure and refusing blind duplicate commit retries.
//!
//! Text-bearing types redact their text from `Debug` output, following the
//! crate-wide host logging rule.

use std::fmt;

use crate::learning::SceneScope;
use crate::protocol::{
    AudioRange, Candidate, CandidateId, CandidateSource, EditorSnapshot, FieldKind, InputRange,
    SessionId,
};
use crate::recall::CONTEXT_ASSOCIATION_BUDGET;

/// Maximum number of Unicode scalars inspected before the cursor.
pub const MAX_CONTEXT_SCALARS: usize = 512;
/// Maximum scalars of a legal full-pinyin input string.
pub const MAX_PINYIN_INPUT_SCALARS: usize = 64;
/// Short English words of at most this many ASCII letters are protected.
pub const SHORT_ENGLISH_MAX_CHARS: usize = 3;
/// Downweight multiplier applied to short English words colliding with full pinyin.
pub const SHORT_ENGLISH_MULTIPLIER: f32 = 0.25;
/// Score multiplier for an allowed candidate.
pub const ALLOWED_MULTIPLIER: f32 = 1.0;
/// Score multiplier for a rejected candidate (rejected candidates are dropped).
pub const REJECTED_MULTIPLIER: f32 = 0.0;
/// Maximum Unicode scalars of a protected literal token.
pub const MAX_PROTECTED_TOKEN_BYTES: usize = 256;

const MAX_SYLLABLE_SCALARS: usize = 6;

/// Standard toneless Hanyu Pinyin syllables.
const PINYIN_SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao", "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi",
    "bian", "biao", "bie", "bin", "bing", "bo", "bu", "ca", "cai", "can", "cang", "cao", "ce",
    "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong",
    "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou",
    "cu", "cuan", "cui", "cun", "cuo", "da", "dai", "dan", "dang", "dao", "de", "dei", "den",
    "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui",
    "dun", "duo", "e", "ei", "en", "eng", "er", "fa", "fan", "fang", "fei", "fen", "feng", "fo",
    "fou", "fu", "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou",
    "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo", "ha", "hai", "han", "hang", "hao",
    "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui", "hun",
    "huo", "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju",
    "juan", "jue", "jun", "ka", "kai", "kan", "kang", "kao", "ke", "ken", "keng", "kong", "kou",
    "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo", "la", "lai", "lan", "lang", "lao",
    "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu", "lo",
    "long", "lou", "lu", "luan", "lun", "luo", "lv", "lve", "ma", "mai", "man", "mang", "mao",
    "me", "mei", "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou",
    "mu", "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang",
    "niao", "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nun", "nuo", "nv", "nve",
    "o", "ou", "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao",
    "pie", "pin", "ping", "po", "pou", "pu", "qi", "qia", "qian", "qiang", "qiao", "qie", "qin",
    "qing", "qiong", "qiu", "qu", "quan", "que", "qun", "ran", "rang", "rao", "re", "ren", "reng",
    "ri", "rong", "rou", "ru", "rua", "ruan", "rui", "run", "ruo", "sa", "sai", "san", "sang",
    "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen",
    "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo",
    "si", "song", "sou", "su", "suan", "sui", "sun", "suo", "ta", "tai", "tan", "tang", "tao",
    "te", "teng", "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun",
    "tuo", "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu", "xi", "xia", "xian",
    "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun", "ya", "yan",
    "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang",
    "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai",
    "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui", "zun",
    "zuo",
];

/// Returns `true` when `input` is composed only of valid toneless pinyin
/// syllables covering the complete input (no digits, punctuation or spaces).
///
/// `docker` and `react` are not legal full pinyin; `openai` may decompose
/// into rare syllables but its entity candidate is not a short English word
/// and is therefore still recalled by [`mixed_script_verdict`].
pub fn is_legal_full_pinyin(input: &str) -> bool {
    if input.is_empty() || input.chars().count() > MAX_PINYIN_INPUT_SCALARS {
        return false;
    }
    if !input.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return false;
    }
    let lower = input.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let len = bytes.len();
    let mut reachable = vec![false; len + 1];
    reachable[0] = true;
    for start in 0..len {
        if !reachable[start] {
            continue;
        }
        let max_end = (start + MAX_SYLLABLE_SCALARS).min(len);
        for end in (start + 1)..=max_end {
            let syllable = &lower[start..end];
            if PINYIN_SYLLABLES.contains(&syllable) {
                reachable[end] = true;
            }
        }
    }
    reachable[len]
}

/// `true` for CJK unified ideographs and extension blocks.
pub fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af
    )
}

/// Classification of the token immediately before the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TokenKind {
    #[default]
    None,
    Cjk,
    Latin,
    Digit,
    Whitespace,
    Punctuation,
    Symbol,
}

fn classify_char(ch: char) -> TokenKind {
    if is_cjk(ch) {
        TokenKind::Cjk
    } else if ch.is_ascii_alphabetic() {
        TokenKind::Latin
    } else if ch.is_ascii_digit() {
        TokenKind::Digit
    } else if ch.is_whitespace() {
        TokenKind::Whitespace
    } else if ch.is_ascii_punctuation() || is_cjk_punctuation(ch) {
        TokenKind::Punctuation
    } else {
        TokenKind::Symbol
    }
}

fn is_cjk_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '，' | '。'
            | '！'
            | '？'
            | '；'
            | '：'
            | '、'
            | '（'
            | '）'
            | '【'
            | '】'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '…'
            | '—'
    )
}

fn is_sentence_separator(ch: char) -> bool {
    matches!(
        ch,
        ',' | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | '，'
            | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '…'
            | '"'
            | '\''
            | '“'
            | '”'
            | '('
            | ')'
            | '（'
            | '）'
    )
}

/// Why conservative mixed-script mode is active (plan §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConservativeReason {
    /// Focused field is privacy protected (password / URL / email / code / unknown).
    ProtectedField,
    /// Trailing token looks like a URL.
    Url,
    /// Trailing token looks like an email address (including `user@`).
    Email,
    /// Trailing token looks like a version number (`v2.1.0`, `2.1.0`).
    Version,
    /// Current line looks like a command line.
    CommandLine,
    /// Trailing token looks like a filesystem path (`/path/to/file`).
    Path,
}

/// Conservative-mode state for mixed input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ConservativeMode {
    /// `true` when literal token preservation applies.
    pub active: bool,
    /// Reason when `active`; `None` otherwise.
    pub reason: Option<ConservativeReason>,
}

impl ConservativeMode {
    /// Normal (non-conservative) mode.
    pub const fn normal() -> Self {
        Self {
            active: false,
            reason: None,
        }
    }

    /// Active conservative mode for `reason`.
    pub const fn active(reason: ConservativeReason) -> Self {
        Self {
            active: true,
            reason: Some(reason),
        }
    }
}

/// Bounded parsed context around the cursor.
#[derive(Clone, PartialEq)]
pub struct CursorContext {
    /// Focused editor field classification.
    pub field_kind: FieldKind,
    /// Last token before the active ASCII input run (association key).
    pub previous_word: String,
    /// Active trailing ASCII `[A-Za-z0-9_]` run before the cursor.
    pub ascii_prefix: String,
    /// Trailing non-separator token before the cursor (literal syntax checks).
    pub trailing_token: String,
    /// Kind of the last non-whitespace token before the cursor.
    pub preceding_kind: TokenKind,
    /// §6.2 conservative mode.
    pub conservative: ConservativeMode,
    /// Number of scalars inspected (capped at [`MAX_CONTEXT_SCALARS`]).
    pub context_scalars: usize,
}

impl CursorContext {
    /// Parses the context from an editor snapshot.
    pub fn parse(snapshot: &EditorSnapshot) -> Self {
        Self::from_before(&snapshot.text_before_cursor, snapshot.field_kind)
    }

    /// Parses the bounded text before the cursor.
    pub fn from_before(before: &str, field_kind: FieldKind) -> Self {
        let total_scalars = before.chars().count();
        let bounded = if total_scalars > MAX_CONTEXT_SCALARS {
            let skip = total_scalars - MAX_CONTEXT_SCALARS;
            let start = before
                .char_indices()
                .nth(skip)
                .map(|(index, _)| index)
                .unwrap_or(before.len());
            &before[start..]
        } else {
            before
        };
        let context_scalars = bounded.chars().count().min(MAX_CONTEXT_SCALARS);
        let (before_ascii, ascii_prefix) = trailing_ascii_split(bounded);
        let previous_word = extract_last_word(before_ascii);
        let preceding_kind = previous_word
            .chars()
            .last()
            .map(classify_char)
            .unwrap_or(TokenKind::None);
        let trailing_token = active_trailing_token(bounded).to_owned();
        let conservative = detect_conservative(field_kind, bounded);
        Self {
            field_kind,
            previous_word,
            ascii_prefix: ascii_prefix.to_owned(),
            trailing_token,
            preceding_kind,
            conservative,
            context_scalars,
        }
    }

    /// `true` when the token before the active input is Chinese.
    pub fn preceding_is_cjk(&self) -> bool {
        self.preceding_kind == TokenKind::Cjk
    }

    /// Active trailing ASCII composition / English prefix.
    pub fn active_input(&self) -> &str {
        &self.ascii_prefix
    }

    /// Gated association-recall entry point (plan §9 association namespace).
    pub fn association_entry(&self) -> AssociationEntry {
        let blocked_reason = if self.field_kind.is_protected() {
            Some(AssociationBlockReason::ProtectedField)
        } else if self.conservative.active {
            Some(AssociationBlockReason::ConservativeMode)
        } else if self.previous_word.is_empty() {
            Some(AssociationBlockReason::NoPreviousWord)
        } else {
            None
        };
        AssociationEntry {
            previous_word: self.previous_word.clone(),
            prefix: self.ascii_prefix.clone(),
            allowed: blocked_reason.is_none(),
            blocked_reason,
            budget: CONTEXT_ASSOCIATION_BUDGET,
            scene_scope: scene_scope_for(self.field_kind),
        }
    }
}

impl fmt::Debug for CursorContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CursorContext")
            .field("field_kind", &self.field_kind)
            .field("previous_word_len", &self.previous_word.chars().count())
            .field("ascii_prefix_len", &self.ascii_prefix.chars().count())
            .field("trailing_token_len", &self.trailing_token.chars().count())
            .field("preceding_kind", &self.preceding_kind)
            .field("conservative", &self.conservative)
            .field("context_scalars", &self.context_scalars)
            .finish()
    }
}

fn trailing_ascii_split(text: &str) -> (&str, &str) {
    let mut start = text.len();
    for (index, ch) in text.char_indices().rev() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            start = index;
        } else {
            break;
        }
    }
    (&text[..start], &text[start..])
}

fn extract_last_word(text: &str) -> String {
    let trimmed = text.trim_end_matches(|ch: char| ch.is_whitespace() || is_sentence_separator(ch));
    let Some(last) = trimmed.chars().last() else {
        return String::new();
    };
    if is_cjk(last) {
        let mut start = trimmed.len();
        for (index, ch) in trimmed.char_indices().rev() {
            if is_cjk(ch) {
                start = index;
            } else {
                break;
            }
        }
        trimmed[start..].to_owned()
    } else if last.is_ascii_alphanumeric() || last == '_' {
        let mut start = trimmed.len();
        for (index, ch) in trimmed.char_indices().rev() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                start = index;
            } else {
                break;
            }
        }
        trimmed[start..].to_owned()
    } else {
        last.to_string()
    }
}

fn active_trailing_token(text: &str) -> &str {
    let Some(last) = text.chars().last() else {
        return "";
    };
    if last.is_whitespace() {
        return "";
    }
    let mut start = text.len();
    for (index, ch) in text.char_indices().rev() {
        if ch.is_whitespace()
            || is_cjk(ch)
            || is_cjk_punctuation(ch)
            || matches!(ch, '"' | '\'' | '(' | ')' | '（' | '）')
        {
            break;
        }
        start = index;
    }
    &text[start..]
}

/// Detects the §6.2 conservative mode from the focused field and text before cursor.
pub fn detect_conservative(field_kind: FieldKind, before_cursor: &str) -> ConservativeMode {
    if field_kind.is_protected() {
        return ConservativeMode::active(ConservativeReason::ProtectedField);
    }
    let token = active_trailing_token(before_cursor);
    if looks_like_url_token(token) {
        return ConservativeMode::active(ConservativeReason::Url);
    }
    if looks_like_email_token(token) {
        return ConservativeMode::active(ConservativeReason::Email);
    }
    if looks_like_version_token(token) {
        return ConservativeMode::active(ConservativeReason::Version);
    }
    if looks_like_command_line(before_cursor) {
        return ConservativeMode::active(ConservativeReason::CommandLine);
    }
    if looks_like_path_token(token) {
        return ConservativeMode::active(ConservativeReason::Path);
    }
    ConservativeMode::normal()
}

fn looks_like_url_token(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    lower.contains("://")
        || lower.contains("http:/")
        || lower.contains("https:/")
        || lower.starts_with("www.")
        || lower.starts_with("ftp.")
}

fn looks_like_email_token(token: &str) -> bool {
    let candidate = token.trim_end_matches('.');
    if candidate.matches('@').count() != 1 {
        return false;
    }
    let Some(at) = candidate.find('@') else {
        return false;
    };
    let local = &candidate[..at];
    let domain = &candidate[at + 1..];
    if local.is_empty()
        || !local
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-'))
    {
        return false;
    }
    if domain.is_empty() {
        // Still typing the domain after `user@`.
        return true;
    }
    domain
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
}

fn looks_like_version_token(token: &str) -> bool {
    let trimmed =
        token.trim_end_matches(|ch: char| matches!(ch, '.' | ',' | ';' | ':' | '!' | '?'));
    if trimmed.is_empty() {
        return false;
    }
    let had_v = trimmed.starts_with('v') || trimmed.starts_with('V');
    let body = if had_v { &trimmed[1..] } else { trimmed };
    if body.is_empty() || !body.starts_with(|ch: char| ch.is_ascii_digit()) {
        return false;
    }
    let core = body.split(['-', '+']).next().unwrap_or(body);
    if core.is_empty() {
        return false;
    }
    let mut groups = core.split('.');
    let Some(first) = groups.next() else {
        return false;
    };
    if first.is_empty() || !first.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let mut dots = 0usize;
    for group in groups {
        dots += 1;
        if group.is_empty() || !group.chars().all(|ch| ch.is_ascii_digit()) {
            return false;
        }
    }
    if had_v {
        // `v2` / `v2.1` / `v2.1.0-beta` while typing, but not words like "version".
        true
    } else {
        // Bare numbers need at least one dotted group (`2.1`, `2.1.0`).
        dots >= 1
    }
}

fn looks_like_path_token(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if lower.starts_with('/') && token.chars().count() >= 2 {
        return token.chars().all(|ch| ch.is_ascii_graphic());
    }
    if lower.starts_with("./") || lower.starts_with("../") || lower.starts_with("~/") {
        return true;
    }
    let bytes = token.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

const SHELL_COMMANDS: &[&str] = &[
    "sudo",
    "git",
    "npm",
    "npx",
    "yarn",
    "pnpm",
    "cargo",
    "rustc",
    "rustup",
    "docker",
    "kubectl",
    "helm",
    "make",
    "cmake",
    "pip",
    "pip3",
    "python",
    "python3",
    "node",
    "deno",
    "bun",
    "ls",
    "cd",
    "pwd",
    "cat",
    "rm",
    "mv",
    "cp",
    "mkdir",
    "curl",
    "wget",
    "ssh",
    "scp",
    "grep",
    "rg",
    "sed",
    "awk",
    "find",
    "chmod",
    "chown",
    "tar",
    "zip",
    "unzip",
    "brew",
    "apt",
    "apt-get",
    "yum",
    "dnf",
    "pacman",
    "systemctl",
    "ps",
    "kill",
    "top",
    "htop",
    "env",
    "export",
];

fn looks_like_command_line(before_cursor: &str) -> bool {
    let line = before_cursor.rsplit('\n').next().unwrap_or("");
    let trimmed = line.trim_start_matches([' ', '\t']);
    for marker in ["$ ", "# ", "% ", "> ", ">>> "] {
        if trimmed.starts_with(marker) {
            return true;
        }
    }
    let Some(first) = trimmed.split_whitespace().next() else {
        return false;
    };
    let rest = &trimmed[first.len()..];
    if rest.is_empty() || !rest.chars().next().is_some_and(char::is_whitespace) {
        return false;
    }
    let lower = first.to_ascii_lowercase();
    SHELL_COMMANDS.contains(&lower.as_str())
}

fn scene_scope_for(field_kind: FieldKind) -> SceneScope {
    match field_kind {
        FieldKind::Normal => SceneScope::GENERAL,
        FieldKind::Password | FieldKind::Unknown => SceneScope::NONE,
        FieldKind::Url => SceneScope::SEARCH,
        FieldKind::Email => SceneScope::EMAIL,
        FieldKind::Code => SceneScope::CODE,
    }
}

/// Why association recall is blocked for a cursor context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssociationBlockReason {
    /// Protected fields never read personal associations.
    ProtectedField,
    /// URL / email / version / command-line / path conservative mode.
    ConservativeMode,
    /// No preceding word is available to key an association.
    NoPreviousWord,
}

/// Gated entry point for context association recall (plan §4.1, §9).
#[derive(Clone, PartialEq)]
pub struct AssociationEntry {
    /// Preceding word / token that keys the association.
    pub previous_word: String,
    /// Active ASCII prefix being typed after the previous word, if any.
    pub prefix: String,
    /// `false` in conservative mode, protected fields or without previous word.
    pub allowed: bool,
    /// Why association is blocked, when blocked.
    pub blocked_reason: Option<AssociationBlockReason>,
    /// Maximum number of returned candidates.
    pub budget: usize,
    /// Scene scope derived from the focused field.
    pub scene_scope: SceneScope,
}

/// One learned association suggestion before candidate materialization.
#[derive(Clone, Debug, PartialEq)]
pub struct AssociationSuggestion {
    /// Previous word used as the semantic association context.
    pub previous: String,
    /// Suggested next word (candidate-owned case and spacing).
    pub word: String,
    /// Optional pinyin reading matched against the active prefix.
    pub reading: Option<String>,
    /// Recall score carried into `Candidate::raw_score`.
    pub score: f32,
}

impl AssociationSuggestion {
    /// Builds a suggestion without a pinyin reading.
    pub fn new(previous: impl Into<String>, word: impl Into<String>, score: f32) -> Self {
        Self {
            previous: previous.into(),
            word: word.into(),
            reading: None,
            score,
        }
    }

    /// Attaches a pinyin reading for prefix matching.
    pub fn with_reading(mut self, reading: impl Into<String>) -> Self {
        self.reading = Some(reading.into());
        self
    }
}

impl AssociationEntry {
    /// Materializes association candidates through the shared candidate protocol.
    ///
    /// Suggestions must match `previous_word`; when `prefix` is non-empty the
    /// candidate word or its reading must start with the prefix (ASCII
    /// case-insensitive). Deterministic order is preserved and capped by
    /// `budget`. Blocked entries always return an empty list.
    pub fn materialize(
        &self,
        suggestions: &[AssociationSuggestion],
        id_start: u64,
        consumed_input: InputRange,
    ) -> Vec<Candidate> {
        if !self.allowed {
            return Vec::new();
        }
        let prefix_lower = self.prefix.to_ascii_lowercase();
        let mut out = Vec::new();
        for suggestion in suggestions {
            if out.len() >= self.budget {
                break;
            }
            if suggestion.previous != self.previous_word || suggestion.word.trim().is_empty() {
                continue;
            }
            if !prefix_lower.is_empty() {
                let word_matches = suggestion
                    .word
                    .to_ascii_lowercase()
                    .starts_with(&prefix_lower);
                let reading_matches = suggestion
                    .reading
                    .as_deref()
                    .is_some_and(|reading| reading.to_ascii_lowercase().starts_with(&prefix_lower));
                if !word_matches && !reading_matches {
                    continue;
                }
            }
            // §6.2: never inject a meaningless lowercase English fragment into a
            // Chinese phrase context.
            if self.previous_word.chars().last().is_some_and(is_cjk)
                && is_short_lowercase_ascii_word(&suggestion.word)
            {
                continue;
            }
            let id = CandidateId(id_start.saturating_add(out.len() as u64));
            let mut candidate = Candidate::new(
                id,
                suggestion.word.clone(),
                CandidateSource::ContextAssociation,
                consumed_input,
            );
            candidate.raw_score = suggestion.score;
            out.push(candidate);
        }
        out
    }
}

impl fmt::Debug for AssociationEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AssociationEntry")
            .field("previous_word_len", &self.previous_word.chars().count())
            .field("prefix_len", &self.prefix.chars().count())
            .field("allowed", &self.allowed)
            .field("blocked_reason", &self.blocked_reason)
            .field("budget", &self.budget)
            .field("scene_scope", &self.scene_scope)
            .finish()
    }
}

/// Why a mixed-script English candidate received its verdict (plan §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixedScriptReason {
    /// Not an English candidate (raw pinyin path or Chinese candidate).
    NotApplicable,
    /// Ordinary allowed candidate.
    Allowed,
    /// Complete English entity matching the whole input (docker/react/OpenAI).
    CompleteEntity,
    /// Conservative mode: candidate preserves the typed literal tokens.
    ConservativeLiteral,
    /// Conservative mode: candidate rewrites a protected literal token.
    ConservativeRewriteBlocked,
    /// Legal full pinyin protects the Chinese candidate from short English words.
    FullPinyinProtected,
    /// Meaningless lowercase English fragment inside Chinese context.
    MeaninglessFragment,
}

/// Result of evaluating one candidate against the §6.2 protection rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixedScriptVerdict {
    /// Candidate may stay in the candidate list.
    pub allowed: bool,
    /// Candidate may occupy the first candidate slot.
    pub allow_first: bool,
    /// Multiplier applied to `Candidate::raw_score`.
    pub score_multiplier: f32,
    /// Rule that produced this verdict.
    pub reason: MixedScriptReason,
}

impl MixedScriptVerdict {
    const fn allow(reason: MixedScriptReason) -> Self {
        Self {
            allowed: true,
            allow_first: true,
            score_multiplier: ALLOWED_MULTIPLIER,
            reason,
        }
    }

    const fn reject(reason: MixedScriptReason) -> Self {
        Self {
            allowed: false,
            allow_first: false,
            score_multiplier: REJECTED_MULTIPLIER,
            reason,
        }
    }
}

/// Returns `true` when `candidate_text` preserves the protected literal tokens
/// of `input` in order at whole-token boundaries (exact case, spacing and
/// punctuation, no normalization).
pub fn preserves_protected_tokens(input: &str, candidate_text: &str) -> bool {
    let tokens = protected_tokens(input);
    if tokens.is_empty() {
        return candidate_text == input;
    }
    let mut at = 0usize;
    for token in tokens {
        let Some(offset) = candidate_text[at..].find(token) else {
            return false;
        };
        let begin = at + offset;
        let end = begin + token.len();
        let is_word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
        let left_ok = !candidate_text[..begin]
            .chars()
            .next_back()
            .is_some_and(is_word);
        let right_ok = !candidate_text[end..].chars().next().is_some_and(is_word);
        if !left_ok || !right_ok {
            return false;
        }
        at = end;
    }
    true
}

/// Explicit case / digit / URL / email / version / path tokens in `input`.
pub fn protected_tokens(input: &str) -> Vec<&str> {
    let tokens: Vec<&str> = input
        .split(|ch: char| !ch.is_ascii_graphic() || matches!(ch, ',' | ';' | '!' | '(' | ')' | '"'))
        .filter(|token| {
            !token.is_empty()
                && token.len() <= MAX_PROTECTED_TOKEN_BYTES
                && (token
                    .bytes()
                    .any(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
                    || token.contains(['@', '/', '\\', '_', '.', ':', '-', '+']))
        })
        .collect();
    if tokens.len() > 64 {
        vec![input]
    } else {
        tokens
    }
}

fn input_has_literal_syntax(input: &str) -> bool {
    !protected_tokens(input).is_empty()
}

fn conservative_literal_allowed(input: &str, candidate_text: &str) -> bool {
    if input.is_empty() {
        return false;
    }
    if candidate_text == input {
        return true;
    }
    input_has_literal_syntax(input) && preserves_protected_tokens(input, candidate_text)
}

/// Number of leading input characters matched case-insensitively by a candidate.
///
/// This is the §6.1 "英文前缀命中长度" feature: `dock` against `Docker` is 4,
/// `docker` against `Docker` is 6.
pub fn english_prefix_hit_len(input: &str, candidate_text: &str) -> usize {
    let mut hit = 0usize;
    for (input_ch, candidate_ch) in input.chars().zip(candidate_text.chars()) {
        if !input_ch.is_ascii() {
            break;
        }
        if input_ch.to_ascii_lowercase() != candidate_ch.to_ascii_lowercase() {
            break;
        }
        hit += 1;
    }
    hit
}

/// `true` when the candidate is a complete English entity matching the full
/// input (case-insensitive; candidate-owned spaces are ignored for comparison
/// but the candidate text itself is never modified).
pub fn is_complete_entity_match(input: &str, candidate_text: &str) -> bool {
    if input.is_empty() || candidate_text.is_empty() {
        return false;
    }
    if !input.is_ascii() || !candidate_text.is_ascii() {
        return false;
    }
    let normalized: String = candidate_text
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace())
        .collect();
    !normalized.is_empty()
        && normalized.chars().any(|ch| ch.is_ascii_alphanumeric())
        && normalized.eq_ignore_ascii_case(input)
}

fn is_short_english_word(text: &str) -> bool {
    let count = text.chars().count();
    count >= 1
        && count <= SHORT_ENGLISH_MAX_CHARS
        && text.chars().all(|ch| ch.is_ascii_alphabetic())
}

fn is_short_lowercase_ascii_word(text: &str) -> bool {
    let count = text.chars().count();
    count >= 1 && count <= SHORT_ENGLISH_MAX_CHARS && text.chars().all(|ch| ch.is_ascii_lowercase())
}

fn is_english_candidate(candidate: &Candidate) -> bool {
    if candidate.source == CandidateSource::RawPinyin {
        return false;
    }
    if candidate.source == CandidateSource::MixedScript {
        return true;
    }
    let text = &candidate.text;
    let has_alpha = text.chars().any(|ch| ch.is_ascii_alphabetic());
    let has_cjk = text.chars().any(is_cjk);
    has_alpha && !has_cjk && text.chars().all(|ch| ch.is_ascii_graphic() || ch == ' ')
}

fn is_meaningless_fragment(
    input: &str,
    input_scalars: u32,
    candidate: &Candidate,
    context: &CursorContext,
) -> bool {
    let text = &candidate.text;
    if text.is_empty() || !text.chars().all(|ch| ch.is_ascii_lowercase()) {
        return false;
    }
    let chinese_context = context.preceding_is_cjk() || is_legal_full_pinyin(input);
    if !chinese_context {
        return false;
    }
    let partial = candidate.consumed_input.end < input_scalars;
    let text_scalars = text.chars().count();
    partial && (text_scalars <= SHORT_ENGLISH_MAX_CHARS || is_legal_full_pinyin(input))
}

/// Evaluates one candidate against the §6.2 mixed-script protection rules.
pub fn mixed_script_verdict(
    input: &str,
    candidate: &Candidate,
    context: &CursorContext,
) -> MixedScriptVerdict {
    if candidate.source == CandidateSource::RawPinyin {
        return MixedScriptVerdict::allow(MixedScriptReason::NotApplicable);
    }
    if context.conservative.active {
        if conservative_literal_allowed(input, &candidate.text) {
            return MixedScriptVerdict::allow(MixedScriptReason::ConservativeLiteral);
        }
        return MixedScriptVerdict::reject(MixedScriptReason::ConservativeRewriteBlocked);
    }
    if !is_english_candidate(candidate) {
        return MixedScriptVerdict::allow(MixedScriptReason::NotApplicable);
    }
    let input_scalars = input.chars().count() as u32;
    if is_meaningless_fragment(input, input_scalars, candidate, context) {
        return MixedScriptVerdict::reject(MixedScriptReason::MeaninglessFragment);
    }
    if is_legal_full_pinyin(input) && is_short_english_word(&candidate.text) {
        return MixedScriptVerdict {
            allowed: true,
            allow_first: false,
            score_multiplier: SHORT_ENGLISH_MULTIPLIER,
            reason: MixedScriptReason::FullPinyinProtected,
        };
    }
    if is_complete_entity_match(input, &candidate.text) {
        return MixedScriptVerdict::allow(MixedScriptReason::CompleteEntity);
    }
    MixedScriptVerdict::allow(MixedScriptReason::Allowed)
}

fn is_full_pinyin_chinese(candidate: &Candidate, input_scalars: u32) -> bool {
    candidate.source != CandidateSource::RawPinyin
        && candidate.text.chars().any(is_cjk)
        && candidate.consumed_input.start == 0
        && candidate.consumed_input.end >= input_scalars
}

/// Applies the §6.2 rules to a whole candidate batch.
///
/// Rejected candidates are dropped, downweighted candidates keep their
/// candidate-owned case/spacing with a reduced `raw_score`, and when a legal
/// full-pinyin input has a full-consumption Chinese candidate, no protected
/// short English candidate is left ahead of that Chinese candidate.
pub fn apply_mixed_script_protection(
    input: &str,
    candidates: Vec<Candidate>,
    context: &CursorContext,
) -> Vec<Candidate> {
    let input_scalars = input.chars().count() as u32;
    let mut kept: Vec<(Candidate, MixedScriptVerdict)> = Vec::with_capacity(candidates.len());
    for mut candidate in candidates {
        let verdict = mixed_script_verdict(input, &candidate, context);
        if !verdict.allowed {
            continue;
        }
        candidate.raw_score *= verdict.score_multiplier;
        kept.push((candidate, verdict));
    }
    if is_legal_full_pinyin(input)
        && kept
            .iter()
            .any(|(candidate, _)| is_full_pinyin_chinese(candidate, input_scalars))
    {
        if let Some(blocked_pos) = kept
            .iter()
            .position(|(_, verdict)| verdict.reason == MixedScriptReason::FullPinyinProtected)
        {
            if let Some(chinese_pos) = kept
                .iter()
                .position(|(candidate, _)| is_full_pinyin_chinese(candidate, input_scalars))
            {
                if blocked_pos < chinese_pos {
                    let chinese = kept.remove(chinese_pos);
                    kept.insert(blocked_pos, chinese);
                }
            }
        }
    }
    kept.into_iter().map(|(candidate, _)| candidate).collect()
}

/// §10 voice input state machine states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VoiceState {
    Idle,
    Recording,
    Recognizing,
    DraftAvailable,
    Polishing,
    CommitPending,
    Committed,
    Failed,
}

/// Metadata carried by every voice result (plan §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceResultMeta {
    /// Active backend session generation.
    pub session_id: SessionId,
    /// Monotonic revision of the voice result.
    pub voice_revision: u64,
    /// Audio sample range covered by this result.
    pub audio_sample_range: AudioRange,
    /// Text range in the shared editor composition.
    pub text_range: InputRange,
    /// Editor epoch the result was captured for.
    pub editor_epoch: u64,
}

/// One voice draft result entering the shared candidate protocol.
#[derive(Clone, PartialEq)]
pub struct VoiceDraftResult {
    /// Draft identifier also used by `InputEvent::VoiceDraft`.
    pub draft_id: u64,
    /// Recognized / polished draft text.
    pub text: String,
    /// Session, revision and range metadata.
    pub meta: VoiceResultMeta,
}

impl VoiceDraftResult {
    /// Builds one voice draft result.
    pub fn new(draft_id: u64, text: impl Into<String>, meta: VoiceResultMeta) -> Self {
        Self {
            draft_id,
            text: text.into(),
            meta,
        }
    }
}

impl fmt::Debug for VoiceDraftResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceDraftResult")
            .field("draft_id", &self.draft_id)
            .field("text_len", &self.text.chars().count())
            .field("meta", &self.meta)
            .finish()
    }
}

/// Commit ticket binding one pending voice draft to its revision and range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceCommitTicket {
    pub draft_id: u64,
    pub voice_revision: u64,
    pub text_range: InputRange,
    pub editor_epoch: u64,
}

/// Errors from the §10 voice/text commit coordination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VoiceError {
    /// Transition is not allowed from the current state.
    InvalidTransition,
    /// Session or editor epoch does not match the active session.
    StaleSession,
    /// No stable draft is available.
    NoStableDraft,
    /// A commit is already pending.
    CommitPending,
    /// No matching pending commit ticket.
    NoPendingCommit,
    /// The same voice revision was already committed (no duplicate insertion).
    DuplicateCommit,
    /// The commit outcome of this revision is unknown; blind retry is refused.
    AmbiguousCommit,
    /// The voice revision does not advance beyond an accepted/committed one.
    RevisionNotAdvancing,
}

impl fmt::Display for VoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTransition => f.write_str("invalid voice state transition"),
            Self::StaleSession => f.write_str("voice result session is stale"),
            Self::NoStableDraft => f.write_str("no stable voice draft"),
            Self::CommitPending => f.write_str("voice commit already pending"),
            Self::NoPendingCommit => f.write_str("no matching pending voice commit"),
            Self::DuplicateCommit => f.write_str("voice revision already committed"),
            Self::AmbiguousCommit => f.write_str("ambiguous voice commit outcome"),
            Self::RevisionNotAdvancing => f.write_str("voice revision not advancing"),
        }
    }
}

impl std::error::Error for VoiceError {}

/// Coordinates voice drafts through the same session/candidate/commit protocol
/// as typed input (plan §10).
pub struct VoiceCommitCoordinator {
    state: VoiceState,
    session: SessionId,
    stable_draft: Option<VoiceDraftResult>,
    pending: Option<VoiceCommitTicket>,
    last_committed_revision: Option<u64>,
    last_ambiguous_revision: Option<u64>,
}

impl VoiceCommitCoordinator {
    /// Creates an idle coordinator bound to `session`.
    pub fn new(session: SessionId) -> Self {
        Self {
            state: VoiceState::Idle,
            session,
            stable_draft: None,
            pending: None,
            last_committed_revision: None,
            last_ambiguous_revision: None,
        }
    }

    /// Current state of the §10 state machine.
    pub fn state(&self) -> VoiceState {
        self.state
    }

    /// Active session generation.
    pub fn session(&self) -> SessionId {
        self.session
    }

    /// Last stable draft retained across polishing/commit failures.
    pub fn stable_draft(&self) -> Option<&VoiceDraftResult> {
        self.stable_draft.as_ref()
    }

    /// Pending commit ticket, if any.
    pub fn pending_commit(&self) -> Option<VoiceCommitTicket> {
        self.pending
    }

    /// Last committed voice revision, if any.
    pub fn last_committed_revision(&self) -> Option<u64> {
        self.last_committed_revision
    }

    /// Binds a new editor/session generation; stale drafts and tickets are dropped.
    pub fn bind_session(&mut self, session: SessionId) {
        if session != self.session {
            self.session = session;
            self.state = VoiceState::Idle;
            self.stable_draft = None;
            self.pending = None;
        }
    }

    /// Starts a new voice recording.
    pub fn start_recording(&mut self) -> Result<(), VoiceError> {
        match self.state {
            VoiceState::Idle
            | VoiceState::Committed
            | VoiceState::Failed
            | VoiceState::DraftAvailable => {
                self.state = VoiceState::Recording;
                self.stable_draft = None;
                self.pending = None;
                Ok(())
            }
            _ => Err(VoiceError::InvalidTransition),
        }
    }

    /// Recording finished; recognition is running.
    pub fn mark_recognizing(&mut self) -> Result<(), VoiceError> {
        if self.state != VoiceState::Recording {
            return Err(VoiceError::InvalidTransition);
        }
        self.state = VoiceState::Recognizing;
        Ok(())
    }

    /// Publishes a recognized draft (or a polished update) for the active session.
    pub fn draft_available(&mut self, draft: VoiceDraftResult) -> Result<(), VoiceError> {
        if draft.meta.session_id != self.session
            || draft.meta.editor_epoch != self.session.editor_epoch
        {
            return Err(VoiceError::StaleSession);
        }
        if self
            .last_committed_revision
            .is_some_and(|revision| draft.meta.voice_revision <= revision)
            || self
                .last_ambiguous_revision
                .is_some_and(|revision| draft.meta.voice_revision <= revision)
        {
            return Err(VoiceError::RevisionNotAdvancing);
        }
        if let Some(existing) = &self.stable_draft {
            if draft.meta.voice_revision < existing.meta.voice_revision {
                return Err(VoiceError::RevisionNotAdvancing);
            }
        }
        match self.state {
            VoiceState::Recognizing
            | VoiceState::DraftAvailable
            | VoiceState::Polishing
            | VoiceState::Failed => {}
            _ => return Err(VoiceError::InvalidTransition),
        }
        if draft.text.trim().is_empty() {
            return Err(VoiceError::NoStableDraft);
        }
        self.stable_draft = Some(draft);
        self.state = VoiceState::DraftAvailable;
        self.pending = None;
        Ok(())
    }

    /// Starts optional polishing of the stable draft.
    pub fn begin_polishing(&mut self) -> Result<(), VoiceError> {
        if self.state != VoiceState::DraftAvailable {
            return Err(VoiceError::InvalidTransition);
        }
        if self.stable_draft.is_none() {
            return Err(VoiceError::NoStableDraft);
        }
        self.state = VoiceState::Polishing;
        Ok(())
    }

    /// Polishing failed (for example a network error); the last stable draft is kept.
    pub fn polish_failed(&mut self) -> Result<(), VoiceError> {
        if self.state != VoiceState::Polishing {
            return Err(VoiceError::InvalidTransition);
        }
        if self.stable_draft.is_none() {
            return Err(VoiceError::NoStableDraft);
        }
        self.state = VoiceState::DraftAvailable;
        Ok(())
    }

    /// Recognition or polishing failed while preserving any last stable draft.
    pub fn fail_recognition(&mut self) -> Result<(), VoiceError> {
        match self.state {
            VoiceState::Recording | VoiceState::Recognizing | VoiceState::Polishing => {
                self.state = VoiceState::Failed;
                self.pending = None;
                Ok(())
            }
            _ => Err(VoiceError::InvalidTransition),
        }
    }

    /// Requests one commit for the stable draft and returns its ticket.
    ///
    /// The metadata must match the stable draft exactly; duplicate commits of
    /// the same revision after success and blind retries after an ambiguous
    /// outcome are both refused.
    pub fn request_commit(
        &mut self,
        meta: &VoiceResultMeta,
    ) -> Result<VoiceCommitTicket, VoiceError> {
        match self.state {
            VoiceState::DraftAvailable | VoiceState::Polishing => {}
            VoiceState::CommitPending => return Err(VoiceError::CommitPending),
            _ => return Err(VoiceError::InvalidTransition),
        }
        if meta.session_id != self.session || meta.editor_epoch != self.session.editor_epoch {
            return Err(VoiceError::StaleSession);
        }
        let Some(draft) = &self.stable_draft else {
            return Err(VoiceError::NoStableDraft);
        };
        if draft.meta != *meta {
            return if meta.voice_revision != draft.meta.voice_revision {
                Err(VoiceError::RevisionNotAdvancing)
            } else {
                Err(VoiceError::StaleSession)
            };
        }
        if self.last_committed_revision == Some(meta.voice_revision) {
            return Err(VoiceError::DuplicateCommit);
        }
        if self.last_ambiguous_revision == Some(meta.voice_revision) {
            return Err(VoiceError::AmbiguousCommit);
        }
        let ticket = VoiceCommitTicket {
            draft_id: draft.draft_id,
            voice_revision: meta.voice_revision,
            text_range: meta.text_range,
            editor_epoch: meta.editor_epoch,
        };
        self.pending = Some(ticket);
        self.state = VoiceState::CommitPending;
        Ok(ticket)
    }

    /// Editor acknowledged the commit was applied; duplicate acks are refused.
    pub fn ack_applied(&mut self, ticket: &VoiceCommitTicket) -> Result<(), VoiceError> {
        if self.state == VoiceState::Committed
            && self.last_committed_revision == Some(ticket.voice_revision)
        {
            return Err(VoiceError::DuplicateCommit);
        }
        if self.state != VoiceState::CommitPending {
            return Err(VoiceError::InvalidTransition);
        }
        if self.pending.as_ref() != Some(ticket) {
            return Err(VoiceError::NoPendingCommit);
        }
        self.pending = None;
        self.state = VoiceState::Committed;
        self.last_committed_revision = Some(ticket.voice_revision);
        self.stable_draft = None;
        Ok(())
    }

    /// Editor explicitly reports the commit was NOT applied; the stable draft
    /// stays available for a deliberate retry.
    pub fn ack_not_applied(&mut self, ticket: &VoiceCommitTicket) -> Result<(), VoiceError> {
        if self.state != VoiceState::CommitPending {
            return Err(VoiceError::InvalidTransition);
        }
        if self.pending.as_ref() != Some(ticket) {
            return Err(VoiceError::NoPendingCommit);
        }
        self.pending = None;
        self.state = VoiceState::DraftAvailable;
        Ok(())
    }

    /// Commit outcome is unknown (for example network failure after write).
    ///
    /// The last stable draft is retained for display, but a blind retry of the
    /// same voice revision is refused (`AmbiguousCommit`) to avoid inserting
    /// the text twice; a new `voice_revision` is required.
    pub fn ack_outcome_unknown(&mut self, ticket: &VoiceCommitTicket) -> Result<(), VoiceError> {
        if self.state != VoiceState::CommitPending {
            return Err(VoiceError::InvalidTransition);
        }
        if self.pending.as_ref() != Some(ticket) {
            return Err(VoiceError::NoPendingCommit);
        }
        self.pending = None;
        self.state = VoiceState::Failed;
        self.last_ambiguous_revision = Some(ticket.voice_revision);
        Ok(())
    }
}

impl fmt::Debug for VoiceCommitCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceCommitCoordinator")
            .field("state", &self.state)
            .field("session", &self.session)
            .field(
                "stable_draft_len",
                &self.stable_draft.as_ref().map(|d| d.text.chars().count()),
            )
            .field("pending", &self.pending)
            .field("last_committed_revision", &self.last_committed_revision)
            .field("last_ambiguous_revision", &self.last_ambiguous_revision)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal_context(before: &str) -> CursorContext {
        CursorContext::from_before(before, FieldKind::Normal)
    }

    fn candidate(
        id: u64,
        text: &str,
        source: CandidateSource,
        start: u32,
        end: u32,
        score: f32,
    ) -> Candidate {
        let mut candidate =
            Candidate::new(CandidateId(id), text, source, InputRange::new(start, end));
        candidate.raw_score = score;
        candidate
    }

    fn assert_close(left: f32, right: f32) {
        assert!((left - right).abs() < 1e-6, "expected {right}, got {left}");
    }

    #[test]
    fn cursor_context_parses_previous_word_and_ascii_prefix() {
        let context = normal_context("我们用nihao");
        assert_eq!(context.previous_word, "我们用");
        assert_eq!(context.ascii_prefix, "nihao");
        assert_eq!(context.active_input(), "nihao");
        assert_eq!(context.preceding_kind, TokenKind::Cjk);
        assert!(context.preceding_is_cjk());
        assert_eq!(context.conservative, ConservativeMode::normal());

        let spaced = normal_context("用 Docker ");
        assert_eq!(spaced.previous_word, "Docker");
        assert_eq!(spaced.ascii_prefix, "");
        assert_eq!(spaced.preceding_kind, TokenKind::Latin);
        assert!(!spaced.preceding_is_cjk());

        let punctuated = normal_context("世界，");
        assert_eq!(punctuated.previous_word, "世界");
        assert_eq!(punctuated.ascii_prefix, "");
        assert!(punctuated.preceding_is_cjk());

        let empty = normal_context("");
        assert_eq!(empty.previous_word, "");
        assert_eq!(empty.ascii_prefix, "");
        assert_eq!(empty.preceding_kind, TokenKind::None);

        let snapshot = EditorSnapshot {
            session: SessionId::INITIAL,
            text_before_cursor: "世界ni".into(),
            text_after_cursor: String::new(),
            selection_start: 0,
            selection_end: 0,
            field_kind: FieldKind::Normal,
        };
        let parsed = CursorContext::parse(&snapshot);
        assert_eq!(parsed.previous_word, "世界");
        assert_eq!(parsed.ascii_prefix, "ni");
    }

    #[test]
    fn cursor_context_debug_redacts_text_and_bounds_length() {
        let context = normal_context("秘密世界nihao");
        let debug = format!("{context:?}");
        assert!(debug.contains("previous_word_len"));
        assert!(debug.contains("ascii_prefix_len"));
        assert!(!debug.contains("秘密"));
        assert!(!debug.contains("世界"));
        assert!(!debug.contains("nihao"));

        let long = "秘".repeat(MAX_CONTEXT_SCALARS + 50);
        let bounded = normal_context(&long);
        assert_eq!(bounded.context_scalars, MAX_CONTEXT_SCALARS);
        // Bounded parsing keeps only the trailing CJK window without panicking.
        assert!(bounded.preceding_is_cjk());
    }

    #[test]
    fn conservative_mode_detects_url_email_version_command_line_and_path() {
        let cases = [
            ("https://example.com/a?q=1", ConservativeReason::Url),
            ("看www.example.com", ConservativeReason::Url),
            ("user@example.com", ConservativeReason::Email),
            ("user@", ConservativeReason::Email),
            ("v2.1.0", ConservativeReason::Version),
            ("2.1.0", ConservativeReason::Version),
            ("v2.1.0-beta", ConservativeReason::Version),
            ("git status", ConservativeReason::CommandLine),
            ("cargo test --offline", ConservativeReason::CommandLine),
            ("$ ls -la", ConservativeReason::CommandLine),
            ("/path/to/file", ConservativeReason::Path),
            ("./run.sh", ConservativeReason::Path),
            ("C:\\work\\file", ConservativeReason::Path),
        ];
        for (text, reason) in cases {
            let context = normal_context(text);
            assert_eq!(
                context.conservative,
                ConservativeMode::active(reason),
                "{text}"
            );
        }

        for text in ["hello", "docker", "version", "2026", "", "世界", "git", "v"] {
            let context = normal_context(text);
            assert_eq!(context.conservative, ConservativeMode::normal(), "{text}");
        }

        let password = CursorContext::from_before("secret", FieldKind::Password);
        assert_eq!(
            password.conservative,
            ConservativeMode::active(ConservativeReason::ProtectedField)
        );
        for field in [
            FieldKind::Url,
            FieldKind::Email,
            FieldKind::Code,
            FieldKind::Unknown,
        ] {
            assert!(CursorContext::from_before("x", field).conservative.active);
        }
    }

    #[test]
    fn legal_full_pinyin_detection() {
        for legal in [
            "nihao", "zhongwen", "shurufa", "xian", "zhuang", "yong", "ai",
        ] {
            assert!(is_legal_full_pinyin(legal), "{legal}");
        }
        for illegal in [
            "", "docker", "react", "user", "path", "zzzzz", "v2.1.0", "ni hao", "nihao2",
        ] {
            assert!(!is_legal_full_pinyin(illegal), "{illegal}");
        }
    }

    #[test]
    fn short_english_cannot_take_first_over_legal_full_pinyin() {
        let context = normal_context("");
        let english = candidate(1, "no", CandidateSource::MixedScript, 0, 5, 0.95);
        let verdict = mixed_script_verdict("nihao", &english, &context);
        assert!(verdict.allowed);
        assert!(!verdict.allow_first);
        assert_close(verdict.score_multiplier, SHORT_ENGLISH_MULTIPLIER);
        assert_eq!(verdict.reason, MixedScriptReason::FullPinyinProtected);

        let chinese = candidate(2, "你好", CandidateSource::PinyinWordGraph, 0, 5, 0.80);
        let protected = apply_mixed_script_protection(
            "nihao",
            vec![english.clone(), chinese.clone()],
            &context,
        );
        assert_eq!(protected.len(), 2);
        assert_eq!(protected[0].text, "你好");
        assert_eq!(protected[1].text, "no");
        assert_close(protected[1].raw_score, 0.95 * SHORT_ENGLISH_MULTIPLIER);

        // Explicit uppercase short token is still short English; AI cannot steal
        // first place when the user typed legal full pinyin `ai`.
        let ai_english = candidate(3, "AI", CandidateSource::MixedScript, 0, 2, 0.9);
        let ai_chinese = candidate(4, "爱", CandidateSource::PinyinWordGraph, 0, 2, 0.7);
        let ai_protected =
            apply_mixed_script_protection("ai", vec![ai_english, ai_chinese], &context);
        assert_eq!(ai_protected[0].text, "爱");
    }

    #[test]
    fn complete_entities_are_recalled_and_keep_candidate_case() {
        let context = normal_context("用 ");
        for (input, text, reason) in [
            ("docker", "Docker", MixedScriptReason::CompleteEntity),
            ("react", "React", MixedScriptReason::CompleteEntity),
            ("openai", "OpenAI", MixedScriptReason::CompleteEntity),
        ] {
            let candidate = candidate(
                1,
                text,
                CandidateSource::MixedScript,
                0,
                input.len() as u32,
                0.9,
            );
            let verdict = mixed_script_verdict(input, &candidate, &context);
            assert!(verdict.allowed, "{input}");
            assert!(verdict.allow_first, "{input}");
            assert_close(verdict.score_multiplier, 1.0);
            assert_eq!(verdict.reason, reason);
            let protected = apply_mixed_script_protection(input, vec![candidate], &context);
            assert_eq!(protected.len(), 1);
            assert_eq!(protected[0].text, text);
            assert_close(protected[0].raw_score, 0.9);
        }

        assert_eq!(english_prefix_hit_len("dock", "Docker"), 4);
        assert_eq!(english_prefix_hit_len("docker", "Docker"), 6);
        assert_eq!(english_prefix_hit_len("zhong", "Docker"), 0);
        assert!(is_complete_entity_match("openai", "OpenAI"));
        assert!(is_complete_entity_match("newyork", "New York"));
        assert!(!is_complete_entity_match("dock", "Docker"));
    }

    #[test]
    fn conservative_mode_blocks_literal_rewrites() {
        let context = normal_context("user@example.com");
        assert_eq!(
            context.conservative,
            ConservativeMode::active(ConservativeReason::Email)
        );
        let raw = candidate(
            1,
            "user@example.com",
            CandidateSource::RawPinyin,
            0,
            16,
            0.5,
        );
        let literal = candidate(
            2,
            "user@example.com",
            CandidateSource::MixedScript,
            0,
            16,
            0.9,
        );
        let rewritten = candidate(3, "user@example", CandidateSource::MixedScript, 0, 12, 0.95);
        let chinese = candidate(4, "用户", CandidateSource::PinyinWordGraph, 0, 16, 0.99);
        let blocked = mixed_script_verdict("user@example.com", &rewritten, &context);
        assert!(!blocked.allowed);
        assert_eq!(
            blocked.reason,
            MixedScriptReason::ConservativeRewriteBlocked
        );
        assert_close(blocked.score_multiplier, 0.0);
        assert!(!mixed_script_verdict("user@example.com", &chinese, &context).allowed);

        let out = apply_mixed_script_protection(
            "user@example.com",
            vec![rewritten, chinese, literal, raw],
            &context,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].text, "user@example.com");
        assert_eq!(out[1].text, "user@example.com");
        assert_eq!(out[0].source, CandidateSource::MixedScript);

        // Version literal: case change and Chinese rewrite are blocked.
        let version_context = normal_context("v2.1.0");
        assert_eq!(
            version_context.conservative,
            ConservativeMode::active(ConservativeReason::Version)
        );
        let wrong_case = candidate(10, "V2.1.0", CandidateSource::MixedScript, 0, 6, 0.9);
        let right_case = candidate(11, "v2.1.0", CandidateSource::MixedScript, 0, 6, 0.8);
        let out =
            apply_mixed_script_protection("v2.1.0", vec![wrong_case, right_case], &version_context);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "v2.1.0");

        // Path literal: pinyin rewrite blocked while normal context allows it.
        let path_context = normal_context("/path/to/file");
        let path_literal = candidate(20, "/path/to/file", CandidateSource::RawPinyin, 0, 13, 0.6);
        let out = apply_mixed_script_protection(
            "/path/to/file",
            vec![
                candidate(21, "/path/to", CandidateSource::MixedScript, 0, 8, 0.9),
                path_literal,
            ],
            &path_context,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "/path/to/file");
    }

    #[test]
    fn meaningless_english_fragments_are_rejected_in_chinese_context() {
        let chinese_context = normal_context("我们正在使用");
        let fragment = candidate(1, "zhon", CandidateSource::MixedScript, 0, 4, 0.9);
        let verdict = mixed_script_verdict("zhongwen", &fragment, &chinese_context);
        assert!(!verdict.allowed);
        assert_eq!(verdict.reason, MixedScriptReason::MeaninglessFragment);
        assert_close(verdict.score_multiplier, 0.0);

        let chinese = candidate(2, "中文", CandidateSource::PinyinWordGraph, 0, 8, 0.8);
        let out =
            apply_mixed_script_protection("zhongwen", vec![fragment, chinese], &chinese_context);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "中文");

        // Complete fragments are not treated as meaningless.
        let complete = candidate(3, "hi", CandidateSource::MixedScript, 0, 2, 0.7);
        let out = apply_mixed_script_protection("hi", vec![complete], &chinese_context);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "hi");
    }

    #[test]
    fn association_entry_gates_materializes_and_caps_budget() {
        let context = normal_context("世界ni");
        let entry = context.association_entry();
        assert!(entry.allowed);
        assert_eq!(entry.previous_word, "世界");
        assert_eq!(entry.prefix, "ni");
        assert_eq!(entry.blocked_reason, None);
        assert_eq!(entry.budget, CONTEXT_ASSOCIATION_BUDGET);
        assert_eq!(entry.scene_scope, SceneScope::GENERAL);

        let suggestions = vec![
            AssociationSuggestion::new("世界", "你好", 0.9).with_reading("nihao"),
            AssociationSuggestion::new("世界", "你", 0.5).with_reading("ni"),
            AssociationSuggestion::new("其他", "你好", 0.8).with_reading("nihao"),
        ];
        let candidates = entry.materialize(&suggestions, 100, InputRange::new(0, 2));
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].text, "你好");
        assert_eq!(candidates[0].id, CandidateId(100));
        assert_eq!(candidates[0].source, CandidateSource::ContextAssociation);
        assert_eq!(candidates[0].consumed_input, InputRange::new(0, 2));
        assert_close(candidates[0].raw_score, 0.9);
        assert_eq!(candidates[1].text, "你");
        assert_eq!(candidates[1].id, CandidateId(101));

        // Without a prefix every matching suggestion is included, capped by budget.
        let no_prefix = normal_context("世界").association_entry();
        let many: Vec<AssociationSuggestion> = (0..CONTEXT_ASSOCIATION_BUDGET + 5)
            .map(|index| AssociationSuggestion::new("世界", format!("词{index}"), 0.1))
            .collect();
        let capped = no_prefix.materialize(&many, 1, InputRange::new(0, 0));
        assert_eq!(capped.len(), CONTEXT_ASSOCIATION_BUDGET);

        // Lowercase ASCII fragments are not injected after a Chinese word.
        let mixed = vec![
            AssociationSuggestion::new("世界", "ab", 0.9),
            AssociationSuggestion::new("世界", "Docker", 0.8),
        ];
        let filtered = no_prefix.materialize(&mixed, 1, InputRange::new(0, 0));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].text, "Docker");

        // Conservative contexts and protected fields block association.
        let url = normal_context("https://a.io");
        let url_entry = url.association_entry();
        assert!(!url_entry.allowed);
        assert_eq!(
            url_entry.blocked_reason,
            Some(AssociationBlockReason::ConservativeMode)
        );
        assert!(url_entry
            .materialize(&suggestions, 1, InputRange::new(0, 0))
            .is_empty());

        let password = CursorContext::from_before("世界", FieldKind::Password);
        let password_entry = password.association_entry();
        assert!(!password_entry.allowed);
        assert_eq!(
            password_entry.blocked_reason,
            Some(AssociationBlockReason::ProtectedField)
        );
        assert_eq!(password_entry.scene_scope, SceneScope::NONE);

        let no_previous = normal_context("ni");
        assert_eq!(
            no_previous.association_entry().blocked_reason,
            Some(AssociationBlockReason::NoPreviousWord)
        );

        let debug = format!("{entry:?}");
        assert!(!debug.contains("世界"));
        assert!(!debug.contains("ni"));
    }

    fn voice_meta(session: SessionId, revision: u64) -> VoiceResultMeta {
        VoiceResultMeta {
            session_id: session,
            voice_revision: revision,
            audio_sample_range: AudioRange {
                start: 0,
                end: 1_600,
            },
            text_range: InputRange::new(0, 2),
            editor_epoch: session.editor_epoch,
        }
    }

    #[test]
    fn voice_state_machine_keeps_stable_draft_on_failure() {
        let session = SessionId::new(3, 1, 4, 2, 1);
        let mut coordinator = VoiceCommitCoordinator::new(session);
        assert_eq!(coordinator.state(), VoiceState::Idle);

        // Invalid transitions are rejected.
        assert_eq!(
            coordinator.mark_recognizing(),
            Err(VoiceError::InvalidTransition)
        );
        assert_eq!(
            coordinator.polish_failed(),
            Err(VoiceError::InvalidTransition)
        );

        assert_eq!(coordinator.start_recording(), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::Recording);
        assert_eq!(coordinator.mark_recognizing(), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::Recognizing);

        let meta = voice_meta(session, 1);
        let draft = VoiceDraftResult::new(10, "你好世界", meta);
        assert_eq!(coordinator.draft_available(draft.clone()), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::DraftAvailable);
        assert_eq!(coordinator.stable_draft(), Some(&draft));

        assert_eq!(coordinator.begin_polishing(), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::Polishing);
        // Network failure while polishing keeps the last stable draft.
        assert_eq!(coordinator.polish_failed(), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::DraftAvailable);
        assert_eq!(coordinator.stable_draft(), Some(&draft));

        // Stale session metadata is rejected.
        let mut stale = draft.clone();
        stale.meta.voice_revision = 2;
        stale.meta.session_id = SessionId::new(4, 1, 4, 2, 1);
        assert_eq!(
            coordinator.draft_available(stale),
            Err(VoiceError::StaleSession)
        );
        assert_eq!(coordinator.stable_draft(), Some(&draft));

        // Debug output redacts the draft text.
        let debug = format!("{coordinator:?}");
        assert!(debug.contains("stable_draft_len"));
        assert!(!debug.contains("你好世界"));

        // New session binding drops the draft and returns to Idle.
        coordinator.bind_session(SessionId::new(3, 2, 5, 2, 1));
        assert_eq!(coordinator.state(), VoiceState::Idle);
        assert_eq!(coordinator.stable_draft(), None);
    }

    #[test]
    fn voice_commit_prevents_duplicate_and_blind_retry() {
        let session = SessionId::new(3, 1, 4, 2, 1);
        let mut coordinator = VoiceCommitCoordinator::new(session);
        coordinator.start_recording().unwrap();
        coordinator.mark_recognizing().unwrap();
        let meta1 = voice_meta(session, 1);
        let draft1 = VoiceDraftResult::new(7, "第一稿", meta1);
        coordinator.draft_available(draft1.clone()).unwrap();
        assert_eq!(
            coordinator.request_commit(&voice_meta(session, 99)),
            Err(VoiceError::RevisionNotAdvancing)
        );

        let ticket = coordinator.request_commit(&meta1).unwrap();
        assert_eq!(coordinator.state(), VoiceState::CommitPending);
        assert_eq!(coordinator.pending_commit(), Some(ticket));
        assert_eq!(
            coordinator.request_commit(&meta1),
            Err(VoiceError::CommitPending)
        );

        // Ambiguous commit outcome: stable draft kept, blind retry of revision 1 refused.
        assert_eq!(coordinator.ack_outcome_unknown(&ticket), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::Failed);
        assert_eq!(coordinator.stable_draft(), Some(&draft1));
        assert_eq!(
            coordinator.draft_available(draft1.clone()),
            Err(VoiceError::RevisionNotAdvancing)
        );

        // A new voice revision is required before trying again.
        let meta2 = voice_meta(session, 2);
        let draft2 = VoiceDraftResult::new(8, "第二稿", meta2);
        coordinator.draft_available(draft2.clone()).unwrap();
        let ticket2 = coordinator.request_commit(&meta2).unwrap();
        assert_eq!(coordinator.ack_applied(&ticket2), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::Committed);
        assert_eq!(coordinator.last_committed_revision(), Some(2));
        assert_eq!(coordinator.stable_draft(), None);

        // Duplicate ack does not write again.
        assert_eq!(
            coordinator.ack_applied(&ticket2),
            Err(VoiceError::DuplicateCommit)
        );

        // Explicit not-applied keeps the stable draft for a deliberate retry.
        coordinator.start_recording().unwrap();
        coordinator.mark_recognizing().unwrap();
        let meta3 = voice_meta(session, 3);
        let draft3 = VoiceDraftResult::new(9, "第三稿", meta3);
        coordinator.draft_available(draft3.clone()).unwrap();
        let ticket3 = coordinator.request_commit(&meta3).unwrap();
        assert_eq!(coordinator.ack_not_applied(&ticket3), Ok(()));
        assert_eq!(coordinator.state(), VoiceState::DraftAvailable);
        assert_eq!(coordinator.stable_draft(), Some(&draft3));
        let retried = coordinator.request_commit(&meta3).unwrap();
        assert_eq!(coordinator.ack_applied(&retried), Ok(()));
    }
}
