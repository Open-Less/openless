//! Trusted application scene facts. Native recognition is supplied by the Host.
use crate::app_style_routing::InputApp;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ApplicationCategory {
    CodingAgent,
    CodeEditor,
    Browser,
    Chat,
    Email,
    Writing,
}
impl ApplicationCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::CodingAgent => "编程 Agent",
            Self::CodeEditor => "编程",
            Self::Browser => "浏览器",
            Self::Chat => "聊天",
            Self::Email => "邮件",
            Self::Writing => "写作与笔记",
        }
    }

    pub fn guidance(self) -> &'static str {
        match self {
            Self::CodingAgent => {
                "面向编程 Agent：保留目标、约束、文件名、命令与验收标准，不虚构需求，不代替执行或补充方案。"
            }
            Self::CodeEditor => {
                "面向代码编辑器：严格保留标识符、符号、路径、命令与缩进，不擅自翻译代码词汇。"
            }
            Self::Browser => {
                "面向浏览器输入框：按当前风格简洁输出，保留网址、参数与搜索关键词，不虚构网页上下文。"
            }
            Self::Chat => "面向聊天消息：保持自然简明与对话语气，避免冗长书面套话。",
            Self::Email => {
                "面向邮件正文：保持条理清晰与得体礼貌，仅在口述含称呼或落款意图时补全。"
            }
            Self::Writing => "面向写作与笔记：保持结构清晰与连贯性，贴合文档语境。",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputPolicy {
    SelectedStyle,
    CodingAgentInstruction,
}
impl OutputPolicy {
    pub fn guidance(self) -> Option<&'static str> {
        match self {
            Self::SelectedStyle => None,
            Self::CodingAgentInstruction => Some(
                "本次输入将交给编程 Agent：保留目标、约束、文件名与验收要求，不虚构需求，不代替执行或补充方案。",
            ),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowserFamily {
    Safari,
    Chromium,
    Ego,
    Dia,
    ChatGptEmbedded,
}

/// Legacy public descriptor; native identifier fields are interpreted only by Host policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplicationRule {
    pub id: &'static str,
    pub name: &'static str,
    pub category: ApplicationCategory,
    pub purpose: &'static str,
    pub output_policy: OutputPolicy,
    pub browser: Option<BrowserFamily>,
    pub macos_bundle_ids: &'static [&'static str],
    pub windows_executable_stems: &'static [&'static str],
    pub aliases: &'static [&'static str],
    pub matching_words: &'static [&'static str],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationScene {
    pub name: &'static str,
    pub category: ApplicationCategory,
    pub purpose: &'static str,
    pub output_policy: OutputPolicy,
}
impl ApplicationRule {
    pub fn scene(&self) -> ApplicationScene {
        ApplicationScene {
            name: self.name,
            category: self.category,
            purpose: self.purpose,
            output_policy: self.output_policy,
        }
    }
}

/// Compatibility view over the Host's shipped discovery descriptors.
pub struct ApplicationRules;
impl std::ops::Deref for ApplicationRules {
    type Target = [ApplicationRule];
    fn deref(&self) -> &Self::Target {
        crate::platform_policy::policy().application_rules()
    }
}
impl IntoIterator for ApplicationRules {
    type Item = &'static ApplicationRule;
    type IntoIter = std::slice::Iter<'static, ApplicationRule>;
    fn into_iter(self) -> Self::IntoIter {
        crate::platform_policy::policy().application_rules().iter()
    }
}
pub const APPLICATION_RULES: ApplicationRules = ApplicationRules;

/// Compatibility entry point; the Host interprets native identity formats.
pub fn recognize(app: &InputApp) -> Option<&'static ApplicationRule> {
    crate::platform_policy::policy().recognize(app)
}
/// Catalog/discovery lookup only; never grants native recognition.
pub fn named_rule(name_or_alias: &str) -> Option<&'static ApplicationRule> {
    crate::platform_policy::policy()
        .application_rules()
        .iter()
        .find(|rule| {
            rule.name.eq_ignore_ascii_case(name_or_alias.trim())
                || rule
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name_or_alias.trim()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agents_use_exact_identity_even_when_the_display_name_changes() {
        for bundle in ["com.todesktop.230313mzl4w4u92", "com.stablyai.orca"] {
            let app = InputApp::macos(bundle, Some("renamed")).unwrap();
            let rule = recognize(&app).unwrap();
            assert_eq!(rule.category, ApplicationCategory::CodingAgent);
            assert!(rule
                .output_policy
                .guidance()
                .unwrap()
                .contains("不虚构需求"));
        }
    }
    #[test]
    fn names_matching_words_and_pending_aliases_never_grant_recognition() {
        for name in [
            "Cursor",
            "Orca",
            "Chrome",
            "Ask anything",
            "Ida",
            "Eagle",
            "light",
            "Agent",
        ] {
            assert!(recognize(&InputApp::macos("example.unknown", Some(name)).unwrap()).is_none());
        }
        assert_eq!(named_rule(" VS Code ").unwrap().id, "vscode");
        assert!(named_rule("Ida").is_none());
        assert!(named_rule("ChatGPT Atlas").is_none());
    }
    #[test]
    fn windows_identity_comes_from_the_process_stem_and_other_platforms_stay_ordinary() {
        assert_eq!(
            recognize(&InputApp {
                id: "windows:process-path-key".into(),
                name: "Cursor".into()
            })
            .unwrap()
            .id,
            "cursor"
        );
        assert!(recognize(&InputApp {
            id: "linux:cursor".into(),
            name: "Cursor".into()
        })
        .is_none());
        assert!(recognize(&InputApp {
            id: "windows:process-path-key".into(),
            name: "Cursor Notes".into()
        })
        .is_none());
    }
}
