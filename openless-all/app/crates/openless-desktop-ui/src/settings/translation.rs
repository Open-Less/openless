use super::Settings;
use crate::{icons, ui as design, View};
use egui::{vec2, Align, FontId, Layout, Rect, RichText, Sense, Ui};
use serde_json::Value;
use std::sync::OnceLock;

fn catalog() -> &'static [Value] {
    static CATALOG: OnceLock<Vec<Value>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../contract/language-catalog.json"))
            .expect("bundled language catalog")
    })
}

fn native_name(value: &str) -> &str {
    let value = value.trim();
    catalog()
        .iter()
        .find(|language| {
            language["nativeName"].as_str() == Some(value)
                || language["code"]
                    .as_str()
                    .is_some_and(|code| code.eq_ignore_ascii_case(value))
                || language["aliases"].as_array().is_some_and(|aliases| {
                    aliases.iter().any(|alias| {
                        alias
                            .as_str()
                            .is_some_and(|alias| alias.eq_ignore_ascii_case(value))
                    })
                })
        })
        .and_then(|language| language["nativeName"].as_str())
        .unwrap_or(value)
}

// Intl.DisplayNames (standard) and Intl.Collator order from the React catalog.
// Codes are lookup keys only. Preferences always retain the catalog's native names.
#[rustfmt::skip]
fn localized_names(locale: &str) -> &'static [(&'static str, &'static str)] {
    match locale {
        "zh-CN" => &[
            ("ar", "阿拉伯语"), ("bg", "保加利亚语"), ("pl", "波兰语"), ("fa", "波斯语"), ("da", "丹麦语"),
            ("de", "德语"), ("ru", "俄语"), ("fr", "法语"), ("zh-Hant", "繁体中文"), ("fil", "菲律宾语"), ("fi", "芬兰语"),
            ("ko", "韩语"), ("nl", "荷兰语"), ("ca", "加泰罗尼亚语"), ("zh-Hans", "简体中文"), ("cs", "捷克语"), ("hr", "克罗地亚语"),
            ("ro", "罗马尼亚语"), ("ms", "马来语"), ("bn", "孟加拉语"), ("pt", "葡萄牙语"), ("ja", "日语"),
            ("sv", "瑞典语"), ("nb", "书面挪威语"), ("sk", "斯洛伐克语"), ("te", "泰卢固语"), ("ta", "泰米尔语"),
            ("th", "泰语"), ("tr", "土耳其语"), ("ur", "乌尔都语"), ("uk", "乌克兰语"), ("es", "西班牙语"),
            ("he", "希伯来语"), ("el", "希腊语"), ("hu", "匈牙利语"), ("it", "意大利语"), ("hi", "印地语"),
            ("id", "印度尼西亚语"), ("en", "英语"), ("vi", "越南语"),
        ],
        "zh-TW" => &[
            ("tr", "土耳其文"), ("zh-Hant", "中文（繁體）"), ("zh-Hans", "中文（簡體）"), ("da", "丹麥文"),
            ("ja", "日文"), ("ca", "加泰蘭文"), ("hu", "匈牙利文"), ("id", "印尼文"), ("hi", "印地文"),
            ("es", "西班牙文"), ("hr", "克羅埃西亞文"), ("he", "希伯來文"), ("el", "希臘文"), ("ta", "坦米爾文"),
            ("bn", "孟加拉文"), ("fr", "法文"), ("fa", "波斯文"), ("pl", "波蘭文"), ("fi", "芬蘭文"),
            ("ar", "阿拉伯文"), ("ru", "俄文"), ("bg", "保加利亞文"), ("en", "英文"), ("nb", "書面挪威文"),
            ("th", "泰文"), ("te", "泰盧固文"), ("uk", "烏克蘭文"), ("ur", "烏都文"), ("ms", "馬來文"),
            ("cs", "捷克文"), ("nl", "荷蘭文"), ("sk", "斯洛伐克文"), ("fil", "菲律賓文"), ("vi", "越南文"),
            ("sv", "瑞典文"), ("it", "義大利文"), ("pt", "葡萄牙文"), ("de", "德文"), ("ko", "韓文"),
            ("ro", "羅馬尼亞文"),
        ],
        "ja" => &[
            ("ar", "アラビア語"), ("it", "イタリア語"), ("id", "インドネシア語"), ("uk", "ウクライナ語"),
            ("ur", "ウルドゥー語"), ("nl", "オランダ語"), ("ca", "カタロニア語"), ("el", "ギリシャ語"),
            ("hr", "クロアチア語"), ("sv", "スウェーデン語"), ("es", "スペイン語"), ("sk", "スロバキア語"),
            ("th", "タイ語"), ("ta", "タミル語"), ("cs", "チェコ語"), ("te", "テルグ語"), ("da", "デンマーク語"),
            ("de", "ドイツ語"), ("tr", "トルコ語"), ("nb", "ノルウェー語(ブークモール)"), ("hu", "ハンガリー語"),
            ("hi", "ヒンディー語"), ("fil", "フィリピノ語"), ("fi", "フィンランド語"), ("fr", "フランス語"),
            ("bg", "ブルガリア語"), ("vi", "ベトナム語"), ("he", "ヘブライ語"), ("fa", "ペルシア語"),
            ("bn", "ベンガル語"), ("pl", "ポーランド語"), ("pt", "ポルトガル語"), ("ms", "マレー語"),
            ("ro", "ルーマニア語"), ("ru", "ロシア語"), ("en", "英語"), ("ko", "韓国語"),
            ("zh-Hans", "中国語 (簡体字)"), ("zh-Hant", "中国語 (繁体字)"), ("ja", "日本語"),
        ],
        "ko" => &[
            ("el", "그리스어"), ("nl", "네덜란드어"), ("nb", "노르웨이어(보크말)"), ("da", "덴마크어"),
            ("de", "독일어"), ("ru", "러시아어"), ("ro", "루마니아어"), ("ms", "말레이어"), ("vi", "베트남어"),
            ("bn", "벵골어"), ("bg", "불가리아어"), ("sv", "스웨덴어"), ("es", "스페인어"), ("sk", "슬로바키아어"),
            ("ar", "아랍어"), ("en", "영어"), ("ur", "우르두어"), ("uk", "우크라이나어"), ("it", "이탈리아어"),
            ("id", "인도네시아어"), ("ja", "일본어"), ("zh-Hans", "중국어(간체)"), ("zh-Hant", "중국어(번체)"),
            ("cs", "체코어"), ("ca", "카탈로니아어"), ("hr", "크로아티아어"), ("ta", "타밀어"), ("th", "태국어"),
            ("te", "텔루구어"), ("tr", "튀르키예어"), ("fa", "페르시아어"), ("pt", "포르투갈어"), ("pl", "폴란드어"),
            ("fr", "프랑스어"), ("fi", "핀란드어"), ("fil", "필리핀어"), ("ko", "한국어"), ("hu", "헝가리어"),
            ("he", "히브리어"), ("hi", "힌디어"),
        ],
        "de" => &[
            ("ar", "Arabisch"), ("bn", "Bengalisch"), ("bg", "Bulgarisch"),
            ("zh-Hant", "Chinesisch (Traditionell)"), ("zh-Hans", "Chinesisch (Vereinfacht)"),
            ("da", "Dänisch"), ("de", "Deutsch"), ("en", "Englisch"), ("fil", "Filipino"),
            ("fi", "Finnisch"), ("fr", "Französisch"), ("el", "Griechisch"),
            ("he", "Hebräisch"), ("hi", "Hindi"), ("id", "Indonesisch"),
            ("it", "Italienisch"), ("ja", "Japanisch"), ("ca", "Katalanisch"),
            ("ko", "Koreanisch"), ("hr", "Kroatisch"), ("ms", "Malaiisch"),
            ("nl", "Niederländisch"), ("nb", "Norwegisch (Bokmål)"), ("fa", "Persisch"),
            ("pl", "Polnisch"), ("pt", "Portugiesisch"), ("ro", "Rumänisch"),
            ("ru", "Russisch"), ("sv", "Schwedisch"), ("sk", "Slowakisch"),
            ("es", "Spanisch"), ("ta", "Tamil"), ("te", "Telugu"), ("th", "Thailändisch"),
            ("cs", "Tschechisch"), ("tr", "Türkisch"), ("uk", "Ukrainisch"),
            ("hu", "Ungarisch"), ("ur", "Urdu"), ("vi", "Vietnamesisch"),
        ],
        "fr" => &[
            ("de", "allemand"), ("en", "anglais"), ("ar", "arabe"), ("bn", "bengali"),
            ("bg", "bulgare"), ("ca", "catalan"), ("zh-Hans", "chinois (simplifié)"),
            ("zh-Hant", "chinois (traditionnel)"), ("ko", "coréen"), ("hr", "croate"),
            ("da", "danois"), ("es", "espagnol"), ("fil", "filipino"), ("fi", "finnois"),
            ("fr", "français"), ("el", "grec"), ("he", "hébreu"), ("hi", "hindi"),
            ("hu", "hongrois"), ("id", "indonésien"), ("it", "italien"), ("ja", "japonais"),
            ("ms", "malais"), ("nl", "néerlandais"), ("nb", "norvégien bokmål"),
            ("ur", "ourdou"), ("fa", "persan"), ("pl", "polonais"), ("pt", "portugais"),
            ("ro", "roumain"), ("ru", "russe"), ("sk", "slovaque"), ("sv", "suédois"),
            ("ta", "tamoul"), ("cs", "tchèque"), ("te", "télougou"), ("th", "thaï"),
            ("tr", "turc"), ("uk", "ukrainien"), ("vi", "vietnamien"),
        ],
        "es" => &[
            ("de", "alemán"), ("ar", "árabe"), ("bn", "bengalí"), ("bg", "búlgaro"),
            ("ca", "catalán"), ("cs", "checo"), ("zh-Hans", "chino (simplificado)"),
            ("zh-Hant", "chino (tradicional)"), ("ko", "coreano"), ("hr", "croata"),
            ("da", "danés"), ("sk", "eslovaco"), ("es", "español"), ("fil", "filipino"),
            ("fi", "finés"), ("fr", "francés"), ("el", "griego"), ("he", "hebreo"),
            ("hi", "hindi"), ("hu", "húngaro"), ("id", "indonesio"), ("en", "inglés"),
            ("it", "italiano"), ("ja", "japonés"), ("ms", "malayo"), ("nl", "neerlandés"),
            ("nb", "noruego bokmal"), ("fa", "persa"), ("pl", "polaco"), ("pt", "portugués"),
            ("ro", "rumano"), ("ru", "ruso"), ("sv", "sueco"), ("th", "tailandés"),
            ("ta", "tamil"), ("te", "telugu"), ("tr", "turco"), ("uk", "ucraniano"),
            ("ur", "urdu"), ("vi", "vietnamita"),
        ],
        _ => &[
            ("ar", "Arabic"), ("bn", "Bangla"), ("bg", "Bulgarian"), ("ca", "Catalan"),
            ("zh-Hans", "Chinese (Simplified)"), ("zh-Hant", "Chinese (Traditional)"),
            ("hr", "Croatian"), ("cs", "Czech"), ("da", "Danish"), ("nl", "Dutch"),
            ("en", "English"), ("fil", "Filipino"), ("fi", "Finnish"), ("fr", "French"),
            ("de", "German"), ("el", "Greek"), ("he", "Hebrew"), ("hi", "Hindi"),
            ("hu", "Hungarian"), ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"),
            ("ko", "Korean"), ("ms", "Malay"), ("nb", "Norwegian Bokmål"), ("fa", "Persian"),
            ("pl", "Polish"), ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"),
            ("sk", "Slovak"), ("es", "Spanish"), ("sv", "Swedish"), ("ta", "Tamil"),
            ("te", "Telugu"), ("th", "Thai"), ("tr", "Turkish"), ("uk", "Ukrainian"),
            ("ur", "Urdu"), ("vi", "Vietnamese"),
        ],
    }
}

fn search_key(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|ch| match ch {
            'ç' | 'č' => Some('c'),
            'ñ' => Some('n'),
            'ê' | 'ế' | 'ệ' | 'é' | 'è' => Some('e'),
            'й' => Some('и'),
            'ü' | 'ú' => Some('u'),
            'ї' => Some('і'),
            'š' => Some('s'),
            'å' | 'â' | 'ă' | 'à' | 'ä' | 'á' => Some('a'),
            'ά' => Some('α'),
            '（' => Some('('),
            '）' => Some(')'),
            'ビ' | 'ピ' => Some('ヒ'),
            'ド' => Some('ト'),
            'ダ' => Some('タ'),
            'ギ' => Some('キ'),
            'デ' => Some('テ'),
            'ペ' | 'ベ' => Some('ヘ'),
            'バ' => Some('ハ'),
            'グ' => Some('ク'),
            'ブ' => Some('フ'),
            'ガ' => Some('カ'),
            'ポ' => Some('ホ'),
            'ö' => Some('o'),
            'ï' | 'í' => Some('i'),
            '\u{300}'..='\u{36f}' => None,
            _ => Some(ch),
        })
        .collect()
}

struct Language<'a> {
    native: &'a str,
    display: &'a str,
    label: String,
    matches: bool,
}

fn choices<'a>(
    ui: &Ui,
    locale: &str,
    existing: impl Iterator<Item = &'a str>,
    query: &str,
) -> Vec<Language<'a>> {
    let catalog = catalog();
    let names = localized_names(locale);
    let needle = search_key(query);
    let mut choices = Vec::with_capacity(catalog.len());
    let mut definitions: Vec<_> = catalog.iter().collect();
    definitions.sort_by_key(|entry| {
        names
            .iter()
            .position(|(code, _)| entry["code"] == *code)
            .unwrap_or(names.len())
    });
    for definition in definitions {
        let Some(native) = definition["nativeName"].as_str() else {
            continue;
        };
        let code = definition["code"].as_str().unwrap_or(native);
        let localized = names
            .iter()
            .find(|(key, _)| *key == code)
            .map(|(_, name)| *name)
            .unwrap_or(native);
        let english = localized_names("en")
            .iter()
            .find(|(key, _)| *key == code)
            .map(|(_, name)| *name)
            .unwrap_or(code);
        // Check the actual fonts used by the tile, including platform-specific fallback fonts.
        let (display, show_native) = ui.fonts_mut(|fonts| {
            let display = if fonts.has_glyphs(&design::medium(12.0), localized) {
                localized
            } else {
                english
            };
            (
                display,
                display != native && fonts.has_glyphs(&FontId::proportional(11.0), native),
            )
        });
        let label = if show_native {
            format!("{display} · {native}")
        } else {
            display.to_owned()
        };
        let matches = needle.is_empty()
            || [
                localized,
                native,
                english,
                code,
                definition["asrCode"].as_str().unwrap_or_default(),
                definition["appleLocale"].as_str().unwrap_or_default(),
            ]
            .into_iter()
            .chain(
                definition["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .any(|value| search_key(value).contains(&needle));
        choices.push(Language {
            native,
            display,
            label,
            matches,
        });
    }
    for native in existing {
        if native.is_empty() || choices.iter().any(|entry| entry.native == native) {
            continue;
        }
        choices.push(Language {
            native,
            display: native,
            label: native.to_owned(),
            matches: search_key(native).contains(&needle),
        });
    }
    choices
}

fn shortcut(ui: &Ui, binding: &Value, fallback: &str) -> String {
    let font = FontId::proportional(12.5);
    let mut parts = Vec::new();
    for key in binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|key| !key.is_empty() && *key != "ModifierChord")
    {
        let (text, symbol) = match key.to_ascii_lowercase().as_str() {
            "shift" => ("Shift", "⇧"),
            "ctrl" | "control" => ("Ctrl", "⌃"),
            "alt" | "option" => ("Alt", "⌥"),
            "cmd" | "super" => (
                if cfg!(windows) {
                    "Win"
                } else if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Super"
                },
                "⌘",
            ),
            _ => (key, key),
        };
        parts.push(
            if cfg!(target_os = "macos") && ui.fonts_mut(|fonts| fonts.has_glyphs(&font, symbol)) {
                symbol
            } else {
                text
            },
        );
    }
    if parts.is_empty() {
        return fallback.to_owned();
    }
    parts.join(if cfg!(target_os = "macos") { "" } else { "+" })
}

fn description(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(12.0)
                .line_height(Some(18.0))
                .color(design::dim(ui)),
        )
        .wrap(),
    );
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(design::semibold(13.5)));
}

fn language_tile(ui: &mut Ui, language: &Language<'_>, width: f32, checked: bool) -> bool {
    let (area, response) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::CheckBox,
            ui.is_enabled(),
            checked,
            language.label.as_str(),
        )
    });
    if !ui.is_rect_visible(area) {
        return false;
    }
    let ink = design::secondary(ui);
    let highlight = checked || response.hovered() || response.has_focus();
    let fill = if highlight {
        ui.visuals().extreme_bg_color
    } else {
        ui.visuals().widgets.inactive.weak_bg_fill
    };
    ui.painter().rect_filled(area, 16, fill);
    let outline = egui::Stroke::new(1.0, design::dim(ui).gamma_multiply(0.45));
    if highlight {
        let stroke = if response.has_focus() {
            egui::Stroke::new(1.0, ui.visuals().hyperlink_color)
        } else {
            outline
        };
        ui.painter()
            .rect_stroke(area, 16, stroke, egui::StrokeKind::Inside);
    }
    let compact = width < 100.0;
    let two_lines = language.label != language.display;
    let center = if compact {
        area.right_top() + vec2(-13.0, if two_lines { 18.0 } else { 27.0 })
    } else {
        area.right_center() - vec2(18.0, 0.0)
    };
    let radius = if compact { 7.0 } else { 8.5 };
    if checked {
        ui.painter().circle_filled(center, radius, ink);
        icons::paint(ui, "check", center, 13.0, ui.visuals().window_fill());
    } else {
        ui.painter().circle_stroke(center, radius - 0.5, outline);
    }
    let inset = if compact { 7.0 } else { 10.0 };
    let text_width = (center.x - area.left() - radius - inset - 3.0).max(1.0);
    let title_height = if two_lines { 30.0 } else { 44.0 };
    let title = Rect::from_min_size(area.min + vec2(inset, 5.0), vec2(text_width, title_height));
    let font = design::medium(if compact { 11.5 } else { 12.0 });
    let color = if checked {
        ui.visuals().text_color()
    } else {
        ink
    };
    let text = ui
        .painter()
        .layout(language.display.to_owned(), font.clone(), color, text_width);
    if text.size().y <= title_height {
        let origin = title.left_center() - vec2(0.0, text.size().y * 0.5);
        ui.painter_at(title).galley(origin, text, color);
    } else {
        design::line(ui, title, language.display, font, color);
    }
    if two_lines {
        let subtitle = if compact {
            Rect::from_min_size(
                area.min + vec2(inset, 33.0),
                vec2(width - inset * 2.0, 16.0),
            )
        } else {
            Rect::from_min_size(area.min + vec2(inset, 30.0), vec2(text_width, 18.0))
        };
        design::line(
            ui,
            subtitle,
            language.native,
            FontId::proportional(11.0),
            design::dim(ui),
        );
    }
    response.on_hover_text(language.label.as_str()).clicked()
}

fn working_card(
    ui: &mut Ui,
    view: &mut View<'_>,
    languages: &[Language<'_>],
    working: &[&str],
    query: &mut String,
    reset_scroll: bool,
) {
    design::panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        title(ui, view.t("translation.working.title"));
        description(ui, view.t("translation.working.desc"));
        ui.add_space(4.0);
        let filtered: Vec<_> = languages
            .iter()
            .filter(|language| language.matches)
            .collect();
        let gap = if ui.available_width() >= 338.0 {
            16.0
        } else {
            10.0
        };
        let columns = (((ui.available_width() + gap) / 88.0).floor() as usize).clamp(1, 4);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("translation-languages")
            .auto_shrink([false, true])
            .max_height(316.0);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        if filtered.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                description(
                    ui,
                    &view
                        .t("emptyStates.noResults.languagesTitle")
                        .replace("{{query}}", query.trim()),
                );
                if ui.button(view.t("emptyStates.clearSearch")).clicked() {
                    query.clear();
                    ui.ctx().request_repaint();
                }
                ui.add_space(16.0);
            });
        } else {
            ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                scroll.show(ui, |ui| {
                    let width = (ui.available_width() + gap) / columns as f32 - gap;
                    for row in filtered.chunks(columns) {
                        ui.horizontal(|ui| {
                            for language in row {
                                let checked = working.contains(&language.native);
                                if language_tile(ui, language, width, checked) {
                                    let mut next = view.prefs()["workingLanguages"]
                                        .as_array()
                                        .cloned()
                                        .unwrap_or_default();
                                    if checked {
                                        next.retain(|value| {
                                            value.as_str().map(native_name) != Some(language.native)
                                        });
                                    } else {
                                        next.push(Value::from(language.native));
                                    }
                                    view.edit("/workingLanguages", Value::Array(next));
                                }
                            }
                        });
                    }
                });
            });
        }
        ui.add_space(4.0);
        description(ui, view.t("translation.languageSupportHint"));
    });
}

fn badge(ui: &Ui, text: &str, right: egui::Pos2, max_width: f32, highlighted: bool) -> Rect {
    let font = design::semibold(11.0);
    let (fill, ink) = if highlighted {
        (ui.visuals().selection.bg_fill, ui.visuals().hyperlink_color)
    } else {
        (ui.visuals().widgets.inactive.weak_bg_fill, design::dim(ui))
    };
    let width = (ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), ink)
        .size()
        .x
        + 16.0)
        .min(max_width);
    let rect = Rect::from_min_size(right - vec2(width, 10.0), vec2(width, 20.0));
    ui.painter().rect_filled(rect, 10, fill);
    if design::line(ui, rect.shrink2(vec2(8.0, 0.0)), text, font, ink) {
        ui.interact(rect, ui.scope_id().with(text), Sense::hover())
            .on_hover_text(text);
    }
    rect
}

fn target_card(
    ui: &mut Ui,
    view: &mut View<'_>,
    languages: &[Language<'_>],
    target: &str,
    hotkey: &str,
    min_height: f32,
) {
    let prefs = view.prefs();
    let raw_target = prefs["translationTargetLanguage"]
        .as_str()
        .unwrap_or_default()
        .trim();
    let redundant = !raw_target.is_empty()
        && prefs["workingLanguages"].as_array().is_some_and(|list| {
            list.len() == 1 && list[0].as_str().map(str::trim) == Some(raw_target)
        });
    let enabled = !target.is_empty() && !redundant;
    design::panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height((min_height - 32.0).max(0.0));
        let (_, header) = ui.allocate_space(vec2(ui.available_width(), 22.0));
        let status = view.t(if enabled {
            "translation.statusEnabled"
        } else {
            "translation.statusDisabled"
        });
        let pill = badge(
            ui,
            status,
            header.right_center(),
            header.width() * 0.4,
            enabled,
        );
        let mut heading = header;
        heading.max.x = pill.left() - 8.0;
        let name = view.t("translation.target.title");
        if design::line(
            ui,
            heading,
            name,
            design::semibold(13.5),
            ui.visuals().text_color(),
        ) {
            ui.interact(heading, ui.scope_id().with("target-title"), Sense::hover())
                .on_hover_text(name);
        }
        ui.add_space(4.0);
        let disabled = view
            .t("translation.target.disabled")
            .replace("{{shortcut}}", hotkey);
        let current = languages.iter().find(|entry| entry.native == target);
        let selected = current.map_or(disabled.as_str(), |entry| entry.label.as_str());
        ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
            let mut next = target;
            egui::ComboBox::from_id_salt("translation-target")
                .width(ui.available_width())
                .truncate()
                .selected_text(RichText::new(selected).size(13.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut next, "", disabled.as_str());
                    // Keep the saved choice reachable while the search filters other options.
                    for entry in current
                        .filter(|entry| !entry.matches)
                        .into_iter()
                        .chain(languages.iter().filter(|entry| entry.matches))
                    {
                        ui.selectable_value(&mut next, entry.native, entry.label.as_str());
                    }
                })
                .response
                .on_hover_text(selected);
            if next != target {
                view.edit("/translationTargetLanguage", Value::from(next));
            }
        });
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
        let packs = view.data("list_style_packs").as_array();
        let active = packs.and_then(|packs| {
            packs
                .iter()
                .find(|pack| pack["active"] == true && pack["enabled"] == true)
                .or_else(|| {
                    packs.iter().find(|pack| {
                        pack["id"] == prefs["activeStylePackId"] && pack["enabled"] == true
                    })
                })
        });
        let style = active
            .map(|pack| crate::styles::pack_name(pack, view))
            .unwrap_or_else(|| {
                view.t(if view.loading("list_style_packs") {
                    "common.loading"
                } else {
                    "translation.style.unavailable"
                })
                .to_owned()
            });
        let width = ui.available_width();
        let badge_width = (ui
            .painter()
            .layout_no_wrap(
                style.clone(),
                design::semibold(11.0),
                ui.visuals().text_color(),
            )
            .size()
            .x
            + 16.0)
            .min(180.0)
            .min(width * 0.42);
        let text_width = (width - badge_width - 12.0).max(1.0);
        let block = ui
            .allocate_ui_with_layout(vec2(text_width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(text_width);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(view.t("translation.style.title"))
                        .font(design::semibold(12.5))
                        .color(design::secondary(ui)),
                );
                description(ui, view.t("translation.style.desc"));
            })
            .response
            .rect;
        badge(
            ui,
            &style,
            egui::pos2(header.right(), block.center().y),
            badge_width,
            active.is_some(),
        );
        if redundant {
            ui.add_space(2.0);
            let warning = ui.visuals().warn_fg_color;
            egui::Frame::new()
                .fill(warning.gamma_multiply(0.08))
                .stroke(egui::Stroke::new(1.0, warning.gamma_multiply(0.24)))
                .corner_radius(12)
                .inner_margin(10)
                .show(ui, |ui| {
                    let text = view
                        .t("translation.target.sameAsWorking")
                        .replace("{{shortcut}}", hotkey);
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(warning)).wrap());
                });
        }
    });
}

fn instructions(ui: &mut Ui, view: &View<'_>, translation: &str) {
    let trigger = shortcut(
        ui,
        &view.prefs()["dictationHotkey"],
        if cfg!(target_os = "macos") {
            "Fn"
        } else {
            "RightControl"
        },
    );
    let steps = [
        "translation.howto.step1",
        "translation.howto.step2",
        "translation.howto.step3",
        "translation.howto.step4",
        "translation.howto.step5",
    ];
    design::panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        title(ui, view.t("translation.howto.title"));
        ui.add_space(4.0);
        let columns = match ui.available_width() {
            w if w >= 790.0 => 5,
            w if w >= 510.0 => 3,
            w if w >= 330.0 => 2,
            _ => 1,
        };
        for (row, group) in steps.chunks(columns).enumerate() {
            ui.columns(columns, |panels| {
                for (index, (&key, panel)) in group.iter().zip(panels).enumerate() {
                    panel.horizontal_top(|ui| {
                        let (_, number) = ui.allocate_space(vec2(18.0, 18.0));
                        let color = ui.visuals().hyperlink_color;
                        ui.painter().circle_filled(
                            number.center(),
                            9.0,
                            ui.visuals().selection.bg_fill,
                        );
                        ui.painter().text(
                            number.center(),
                            egui::Align2::CENTER_CENTER,
                            row * columns + index + 1,
                            design::semibold(11.0),
                            color,
                        );
                        let text = view
                            .t(key)
                            .replace("{{trigger}}", &trigger)
                            .replace("{{shortcut}}", translation);
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .size(12.5)
                                    .line_height(Some(19.0))
                                    .color(design::secondary(ui)),
                            )
                            .wrap(),
                        );
                    });
                }
            });
        }
    });
}

impl Settings {
    pub(crate) fn translation(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read("list_style_packs");
        egui::ScrollArea::vertical()
            .id_salt("translation-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(view.t("translation.title"));
                ui.label(RichText::new(view.t("translation.desc")).size(13.0).weak());
                ui.add_space(16.0);
                if !view.prefs().is_object() {
                    if view.loading("get_settings_snapshot") {
                        ui.spinner();
                        ui.weak(view.t("common.loading"));
                    } else {
                        ui.label(view.t("emptyStates.failed.translationTitle"));
                        if ui.button(view.t("emptyStates.tryAgain")).clicked() {
                            view.actions.invalidate.push("get_settings_snapshot");
                            ui.ctx().request_repaint();
                        }
                    }
                    return;
                }
                let working: Vec<_> = view.prefs()["workingLanguages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(native_name)
                    .collect();
                let target = native_name(
                    view.prefs()["translationTargetLanguage"]
                        .as_str()
                        .unwrap_or_default(),
                );
                let hotkey = shortcut(ui, &view.prefs()["translationHotkey"], "Shift");
                let count = view
                    .t("translation.selectedLanguages")
                    .replace("{{count}}", &working.len().to_string());
                let count_width = ui
                    .painter()
                    .layout_no_wrap(count.clone(), FontId::proportional(12.0), design::dim(ui))
                    .size()
                    .x;
                let width = ui.available_width();
                let search_width = if width >= count_width + 254.0 {
                    (width - count_width - 16.0).min(440.0)
                } else {
                    width.min(440.0)
                };
                let before = self.language_query.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.allocate_ui_with_layout(
                        vec2(search_width, 36.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            design::search(
                                ui,
                                &mut self.language_query,
                                view.t("translation.searchLanguages"),
                                view.t("emptyStates.clearSearch"),
                                false,
                            );
                        },
                    );
                    description(ui, &count);
                });
                ui.add_space(4.0);
                let languages = choices(
                    ui,
                    view.locale,
                    working.iter().copied().chain(std::iter::once(target)),
                    &self.language_query,
                );
                let reset_scroll = before != self.language_query;
                if width >= 620.0 {
                    let gap = 16.0;
                    let left = (width + gap) * 7.0 / 12.0 - gap;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let layout = Layout::top_down(Align::Min);
                        let height = ui
                            .allocate_ui_with_layout(vec2(left, 470.0), layout, |ui| {
                                working_card(
                                    ui,
                                    view,
                                    &languages,
                                    &working,
                                    &mut self.language_query,
                                    reset_scroll,
                                );
                            })
                            .response
                            .rect
                            .height();
                        ui.allocate_ui_with_layout(vec2(width - left - gap, 0.0), layout, |ui| {
                            target_card(ui, view, &languages, target, &hotkey, height);
                        });
                    });
                } else {
                    working_card(
                        ui,
                        view,
                        &languages,
                        &working,
                        &mut self.language_query,
                        reset_scroll,
                    );
                    ui.add_space(4.0);
                    target_card(ui, view, &languages, target, &hotkey, 0.0);
                }
                ui.add_space(4.0);
                instructions(ui, view, &hotkey);
            });
    }
}
