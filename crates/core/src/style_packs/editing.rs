//! Style authoring rules shared by draft editors, import/export and publishing.
use super::{
    StylePack, StylePackKind, UserPreferences, BUILTIN_STYLE_PACK_FORMAL_ID,
    BUILTIN_STYLE_PACK_LIGHT_ID, BUILTIN_STYLE_PACK_RAW_ID, BUILTIN_STYLE_PACK_STRUCTURED_ID,
};
use crate::{BackendError, BackendErrorCode};

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Property {
    Name,
    Author,
    Version,
    Tags,
    Description,
    Model,
    Compatibility,
    Dictation,
    Selection,
    Voice,
}

impl Property {
    pub fn text(self, pack: &StylePack) -> std::borrow::Cow<'_, str> {
        use Property::*;
        let value: &str = match self {
            Name => &pack.name,
            Author => pack.author.as_deref().unwrap_or_default(),
            Version => &pack.version,
            Tags => return pack.tags.join(", ").into(),
            Description => &pack.description,
            Model => pack.recommended_model.as_deref().unwrap_or_default(),
            Compatibility => pack.compatible_app_version.as_deref().unwrap_or_default(),
            Dictation => &pack.prompt,
            Selection => &pack.selection_prompt,
            Voice => &pack.voice_edit_prompt,
        };
        value.into()
    }
    pub fn set(self, pack: &mut StylePack, text: String) {
        use Property::*;
        match self {
            Name => pack.name = text,
            Author => pack.author = optional(text),
            Version => pack.version = text,
            Tags => {
                pack.tags = text
                    .split([',', '，'])
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            Description => pack.description = text,
            Model => pack.recommended_model = optional(text),
            Compatibility => pack.compatible_app_version = optional(text),
            Dictation => pack.prompt = text,
            Selection => pack.selection_prompt = text,
            Voice => pack.voice_edit_prompt = text,
        }
    }
}

fn optional(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

impl super::StylePackExample {
    pub fn set_title(&mut self, text: String) {
        self.title = optional(text);
    }
}

impl StylePack {
    pub fn from_local_template(name: String, description: String) -> Self {
        let mut pack: Self =
            serde_json::from_str(include_str!("template.json")).expect("embedded style template");
        pack.name = name;
        pack.description = description;
        pack
    }

    pub fn is_editable(&self) -> bool {
        self.kind == StylePackKind::Imported
    }

    pub fn is_raw(&self) -> bool {
        self.id == BUILTIN_STYLE_PACK_RAW_ID
    }

    pub fn is_selected(&self, prefs: &UserPreferences, selection: bool) -> bool {
        if selection {
            self.id == prefs.selection_polish_style_pack_id
        } else {
            self.id == prefs.active_style_pack_id
        }
    }
}

pub(crate) const STYLE_PACK_CHANGED: &str = "stylePackChanged";

impl BackendError {
    pub fn is_style_pack_conflict(&self) -> bool {
        self.code == BackendErrorCode::InvalidState && self.message == STYLE_PACK_CHANGED
    }
}

/// The raw preset is offered separately. Imported packs keep store order.
pub fn order_style_packs(packs: &mut Vec<&StylePack>) {
    packs.retain(|pack| !pack.is_raw());
    packs.sort_by_key(|pack| match pack.id.as_str() {
        BUILTIN_STYLE_PACK_LIGHT_ID => 1,
        BUILTIN_STYLE_PACK_STRUCTURED_ID => 2,
        BUILTIN_STYLE_PACK_FORMAL_ID => 3,
        _ if !pack.is_editable() => 0,
        _ => 4,
    });
}

pub fn selectable_pack_count(packs: &[StylePack], selection: bool) -> usize {
    packs
        .iter()
        .filter(|pack| !selection || !pack.is_raw())
        .count()
}

pub fn normalized_origin_author<'a>(origin: Option<&'a str>, dev_login: &str) -> Option<&'a str> {
    let dev = dev_login.trim();
    origin
        .map(str::trim)
        .filter(|author| !author.is_empty() && *author != dev)
}

pub fn archive_name(id: &str) -> String {
    let stem: String = id
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .take(90)
        .collect();
    format!("openless-{stem}.zip")
}

/// Keep the renderer in the host. Only validated SVG reaches it.
pub fn import_style_icon(
    path: &std::path::Path,
    render: impl FnOnce(&str) -> anyhow::Result<Vec<u8>>,
) -> anyhow::Result<Vec<u8>> {
    use anyhow::ensure;
    use openless_application::desktop_files::read_bounded;
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg")),
        "Expected SVG"
    );
    let source = String::from_utf8(read_bounded(path, 256 * 1024)?)?;
    validate_style_icon_svg(&source)?;
    let png = render(&source)?;
    validate_rendered_icon(&png)?;
    Ok(png)
}

fn validate_style_icon_svg(source: &str) -> anyhow::Result<()> {
    use anyhow::ensure;
    let document = roxmltree::Document::parse(source)?;
    ensure!(
        document.root_element().tag_name().name() == "svg",
        "Invalid root element"
    );
    for element in document.descendants().filter(|item| item.is_element()) {
        ensure!(
            !matches!(
                element.tag_name().name(),
                "script"
                    | "image"
                    | "foreignObject"
                    | "feImage"
                    | "iframe"
                    | "object"
                    | "embed"
                    | "animate"
                    | "animateMotion"
                    | "animateTransform"
                    | "set"
            ),
            "Unsupported SVG content"
        );
        for attr in element.attributes() {
            ensure!(
                attr.name() != "href" || attr.value().trim_start().starts_with('#'),
                "External reference"
            );
        }
    }
    Ok(())
}

fn validate_rendered_icon(png: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(
        png.len() <= crate::style_pack_archive::MAX_ICON_BYTES,
        "Icon too large"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_tags_optional_fields_and_prompt_preserves_the_draft_contract() {
        let mut pack = StylePack::default();
        Property::Tags.set(&mut pack, " 异形， Rust,，,FFI ，FFI ".to_owned());
        assert_eq!(pack.tags, ["异形", "Rust", "FFI", "FFI"]);
        Property::Model.set(&mut pack, String::new());
        assert_eq!(pack.recommended_model, None);
        Property::Author.set(&mut pack, "  dev  ".to_owned());
        assert_eq!(pack.author.as_deref(), Some("  dev  "));
        Property::Dictation.set(&mut pack, "  keep\n".to_owned());
        assert_eq!(pack.prompt, "  keep\n");
    }

    #[test]
    fn selection_count_excludes_only_the_separate_raw_entry() {
        let mut packs = crate::builtin_style_packs();
        assert_eq!(super::selectable_pack_count(&packs, false), 5);
        assert_eq!(super::selectable_pack_count(&packs, true), 4);
        packs.retain(|item| item.id != "builtin.raw");
        assert_eq!(super::selectable_pack_count(&packs, true), 4);
    }

    #[test]
    fn ordering_preserves_user_packs_and_separates_raw() {
        let mut source = crate::builtin_style_packs();
        for name in ["z", "a"] {
            source.push(StylePack {
                id: name.into(),
                ..StylePack::default()
            });
        }
        let mut visible: Vec<_> = source.iter().collect();
        order_style_packs(&mut visible);
        assert_eq!(
            visible.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            [
                crate::BUILTIN_INTENT_ID,
                BUILTIN_STYLE_PACK_LIGHT_ID,
                BUILTIN_STYLE_PACK_STRUCTURED_ID,
                BUILTIN_STYLE_PACK_FORMAL_ID,
                "z",
                "a"
            ]
        );
    }

    #[test]
    fn origin_author_normalization_handles_whitespace_and_self_login() {
        assert_eq!(normalized_origin_author(None, "dev"), None);
        assert_eq!(normalized_origin_author(Some("   "), "dev"), None);
        assert_eq!(normalized_origin_author(Some(" dev "), "dev"), None);
        assert_eq!(
            normalized_origin_author(Some(" octocat "), "dev"),
            Some("octocat")
        );
    }

    #[test]
    fn template_is_local_and_editable_with_no_source_id() {
        let draft = StylePack::from_local_template("new".into(), "description".into());
        assert!(draft.id.is_empty());
        assert!(draft.is_editable());
        assert_eq!(draft.name, "new");
        assert_eq!(draft.description, "description");
        assert!(draft.prompt.contains("{{HOTWORDS}}"));
        assert!(!draft.selection_prompt.is_empty());
        assert!(draft.voice_edit_prompt.is_empty());
    }

    #[test]
    fn icon_input_allows_local_elements_and_rejects_embedded_resources() {
        assert!(validate_style_icon_svg("<svg><use href='#path'/></svg>").is_ok());
        for invalid in [
            "<svg><use href='a.svg'/></svg>",
            "<image/>",
            "<svg><image/></svg>",
        ] {
            assert!(validate_style_icon_svg(invalid).is_err());
        }
        assert!(validate_rendered_icon(&vec![0; 65536]).is_ok());
        assert!(validate_rendered_icon(&vec![0; 65537]).is_err());
    }

    #[test]
    fn export_name_drops_separators_and_truncates_the_stem() {
        assert_eq!(archive_name("./a/../测试:_-?"), "openless-a测试_-.zip");
        assert_eq!(
            archive_name(&"字".repeat(100)),
            format!("openless-{}.zip", "字".repeat(90))
        );
    }
}
