use openless_values::{LanguageTag, Revision, StyleId};

/// Static prompt helpers only. Absent sections are disabled. Ambient
/// application, document, transcript and history content stay private.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct StyleRuntimePreview {
    pub context: Option<String>,
    pub hotword: Option<String>,
    pub history: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleDocument {
    pub selection_prompt: Option<String>,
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
pub struct StyleBundle {
    pub document: StyleDocument,
    pub metadata: StyleMetadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StyleMode {
    Raw,
    Light,
    Structured,
    Formal,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StyleMetadata {
    pub base_mode: Option<StyleMode>,
    pub author: Option<String>,
    pub version: Option<String>,
    pub tags: Vec<String>,
    pub recommended_model: Option<String>,
    pub compatible_app_version: Option<String>,
    pub voice_edit_prompt: Option<String>,
    #[serde(
        alias = "orionPackId",
        alias = "orion_pack_id",
        alias = "origin_pack_id"
    )]
    pub origin_pack_id: Option<String>,
    #[serde(
        alias = "orionAuthorLogin",
        alias = "orion_author_login",
        alias = "origin_author_login"
    )]
    pub origin_author_login: Option<String>,
    pub example_titles: Vec<Option<String>>,
    /// Binary assets and device-local timestamps have their own storage encoding.
    #[serde(skip)]
    pub icon_png: Option<Vec<u8>>,
    #[serde(skip)]
    pub updated_at: Option<openless_values::WallTimestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StylePack {
    pub metadata: Box<StyleMetadata>,
    pub builtin: bool,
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
    pub note: Option<String>,
    pub hits: u64,
    pub learned: bool,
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
    pub learned: bool,
    pub is_regex: bool,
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
    pub record: Option<openless_values::RecordId>,
    pub id: SuggestionId,
    pub change: SuggestedChange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingCategory {
    pub id: String,
    pub name: String,
    pub style: Option<StyleId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeState {
    /// Distinguish an explicit removal from an application never seen before.
    pub unassigned: Vec<ApplicationId>,
    pub categories: Vec<RoutingCategory>,
    pub memberships: Vec<(ApplicationId, String)>,
    pub selection_style: Option<StyleId>,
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
    SaveCategory(RoutingCategory),
    DeleteCategory(String),
    SetMembership {
        application: ApplicationId,
        category: Option<String>,
    },
    SaveStyle(StylePack),
    SetStyleIcon {
        style: StyleId,
        png: Option<Vec<u8>>,
    },
    DeleteStyle(StyleId),
    SelectStyle(Option<StyleId>),
    SelectSelectionStyle(Option<StyleId>),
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
    ClearExpression,
    LearnEdit {
        record: openless_values::RecordId,
        expected_revision: Revision,
        corrected: String,
    },
    SavePresetTerms {
        expected_revision: Revision,
        preset: VocabularyPreset,
        terms: Vec<String>,
    },
    ImportVocabulary {
        expected_revision: Revision,
        preset: Option<VocabularyPresetId>,
        terms: Vec<String>,
    },
    ImportArchive {
        expected_revision: Revision,
        bytes: Vec<u8>,
    },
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

/// Content and platform identifiers come from the shipped product catalog.
pub struct LibraryCatalog {
    pub raw: StyleBundle,
    pub light: StyleBundle,
    pub structured: StyleBundle,
    pub formal: StyleBundle,
    pub intent: StyleBundle,
    pub applications: Vec<CatalogApplication>,
    pub presets: Vec<CatalogPreset>,
}
pub struct CatalogPreset {
    pub id: VocabularyPresetId,
    pub name: String,
    pub terms: Vec<(VocabularyId, String)>,
}
pub struct CatalogApplication {
    pub application: ApplicationId,
    pub catalog_id: String,
    pub category: String,
}
/// Reserved built-in identifiers shared by initial setup and official-release migration.
pub fn builtin_id(key: &str) -> Option<StyleId> {
    Some(StyleId(match key {
        "builtin.raw" => 1,
        "builtin.light" => 2,
        "builtin.structured" => 3,
        "builtin.formal" => 4,
        "openless.intent-reconstruction" => 5,
        _ => return None,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpressionFeature {
    LineBreaks,
    Exclamations,
    TerminalPunctuation,
    ListUsage,
    CourteousTone,
    ConciseWording,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpressionDirection {
    pub feature: ExpressionFeature,
    pub more: bool,
}
/// Local evidence contains no original text, edited text or prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionSample {
    pub record: openless_values::RecordId,
    pub day: i32,
    pub signals: [i8; 6],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionProfile {
    pub revision: Revision,
    pub samples: Vec<ExpressionSample>,
}
