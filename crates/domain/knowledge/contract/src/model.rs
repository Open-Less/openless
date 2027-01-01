use openless_values::{LanguageTag, Revision, StyleId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleDocument {
    pub name: String,
    pub description: String,
    pub instruction: String,
    pub examples: Vec<StyleExample>,
    pub output_language: Option<LanguageTag>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleExample {
    pub input: String,
    pub output: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StylePack {
    pub id: StyleId,
    pub document: StyleDocument,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleRuleId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplicationId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleDestination {
    Application(ApplicationId),
    BrowserScene {
        browser: Option<ApplicationId>,
        /// Host name or domain without credentials, path parameters, or a fragment.
        domain: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleRoutingRule {
    pub id: StyleRuleId,
    pub destination: StyleDestination,
    pub style: StyleId,
    pub enabled: bool,
    /// Rules with smaller priority values are evaluated first.
    pub priority: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VocabularyId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VocabularyEntry {
    pub id: VocabularyId,
    pub term: String,
    pub pronunciation: Option<String>,
    pub language: Option<LanguageTag>,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VocabularyPresetId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VocabularyPreset {
    pub id: VocabularyPresetId,
    pub name: String,
    pub entries: Vec<VocabularyId>,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorrectionId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorrectionRule {
    pub id: CorrectionId,
    pub original: String,
    pub replacement: String,
    pub language: Option<LanguageTag>,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuggestionId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestedChange {
    Vocabulary {
        term: String,
        language: Option<LanguageTag>,
    },
    Correction {
        original: String,
        replacement: String,
        language: Option<LanguageTag>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeSuggestion {
    pub id: SuggestionId,
    pub change: SuggestedChange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeState {
    pub revision: Revision,
    pub active_style: Option<StyleId>,
    pub styles: Vec<StylePack>,
    pub routing_rules: Vec<StyleRoutingRule>,
    pub vocabulary: Vec<VocabularyEntry>,
    pub vocabulary_presets: Vec<VocabularyPreset>,
    pub corrections: Vec<CorrectionRule>,
    pub suggestions: Vec<KnowledgeSuggestion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnowledgeChange {
    SaveStyle(StylePack),
    DeleteStyle(StyleId),
    SelectStyle(Option<StyleId>),
    SaveRoutingRule(StyleRoutingRule),
    DeleteRoutingRule(StyleRuleId),
    SaveVocabulary(VocabularyEntry),
    DeleteVocabulary(VocabularyId),
    SaveVocabularyPreset(VocabularyPreset),
    DeleteVocabularyPreset(VocabularyPresetId),
    SaveCorrection(CorrectionRule),
    DeleteCorrection(CorrectionId),
    AddSuggestion(KnowledgeSuggestion),
    RemoveSuggestion(SuggestionId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeCommit {
    pub expected_revision: Revision,
    pub changes: Vec<KnowledgeChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnowledgeCommand {
    Update(KnowledgeCommit),
    ImportStyle {
        expected_revision: Revision,
        document: StyleDocument,
    },
    ExportStyle(StyleId),
    ReviewSuggestion {
        expected_revision: Revision,
        suggestion: SuggestionId,
        accept: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnowledgeStoreError {
    Conflict { current: Revision },
    NotFound,
    InvalidChange,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleExchangeError {
    UnsupportedVersion,
    InvalidDocument,
}
