use super::*;

impl Desktop {
    pub(in crate::desktop) fn prepare_dictionary(
        &mut self,
        editor: &Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.vocab.finish_editor();
        let extra = match editor {
            Editor::Group(group) => Some((
                group
                    .as_ref()
                    .map(|g| g.phrases.join("\n"))
                    .unwrap_or_default(),
                true,
            )),
            Editor::Rule(rule) => Some((rule.replacement.clone(), false)),
            _ => None,
        };
        if let Some((value, multiline)) = extra {
            self.vocab.extra = Some(cx.new(|cx| {
                let mut field = InputState::new(window, cx).multi_line(multiline);
                field.set_value(value, window, cx);
                field
            }));
        }
        match editor {
            Editor::Word(_, _, word) => Some(word.clone()),
            Editor::Group(group) => group.as_ref().map(|g| g.name.clone()),
            Editor::Rule(rule) => Some(rule.pattern.clone()),
            _ => None,
        }
    }

    pub(in crate::desktop) fn dictionary_panel(
        &self,
        editor: &Editor,
        mut panel: Div,
        cx: &Context<Self>,
    ) -> Div {
        let input = self.dialog_field.as_ref().unwrap();
        let s = self.scale();
        match editor {
            Editor::Group(_) => panel
                .child(self.label(self.t("vocabGroups.name")))
                .child(self.text_field(input))
                .child(self.label(self.t("vocabGroups.lines")))
                .child(
                    self.text_field(self.vocab.extra.as_ref().unwrap())
                        .multiline(180.),
                ),
            Editor::Rule(_) => panel
                .child(self.text_field(input))
                .child(self.label("↓"))
                .child(self.text_field(self.vocab.extra.as_ref().unwrap()))
                .child(self.label(self.t("vocab.corrections.tip"))),
            Editor::DeleteGroup(group) => panel.child(
                self.t("vocabGroups.deleteConfirm")
                    .replace("{{name}}", &group.name),
            ),
            Editor::Remove(_, ids) => {
                let text = self
                    .data
                    .words
                    .iter()
                    .filter(|w| ids.contains(&w.id))
                    .take(10)
                    .map(|w| w.phrase.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ");
                panel
                    .child(
                        self.t("vocab.deleteSelected")
                            .replace("{{count}}", &ids.len().to_string()),
                    )
                    .child(self.label(text).line_clamp(3))
            }
            Editor::RemoveRules(ids) => panel.child(format!(
                "{} ({})",
                self.t("vocab.corrections.removeAllLearned"),
                ids.len()
            )),
            Editor::Word(..) => panel.child(self.text_field(input)),
            Editor::Add(_) => {
                panel = panel
                    .child(self.label(self.t("vocab.newWordDesc")))
                    .child(self.text_field(input).height(40.));
                let mut items = self.row().flex_wrap().gap(px(8. * s));
                for (index, template) in self.data.templates.iter().enumerate() {
                    let key = template.id.clone();
                    let active = self.vocab.templates.contains(&template.id);
                    let count = self
                        .t("vocab.newWordTemplateCount")
                        .replace("{{count}}", &template.phrases.len().to_string());
                    let display_name = if self.language() == "zh" {
                        template.name.clone()
                    } else {
                        match template.id.as_str() {
                            "programmer" | "ai-dev" | "programming" | "dev" => {
                                "Software & AI".into()
                            }
                            "product-design" | "product" | "design" => "Product & Design".into(),
                            "finance-ops" | "finance" => "Business & Finance".into(),
                            "medical" => "Medical".into(),
                            "legal" => "Legal".into(),
                            _ => template.name.clone(),
                        }
                    };
                    items = items.child(self.ol_button(
                        ("template", index),
                        format!("{display_name} · {count}"),
                        if active {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            if !view.vocab.templates.remove(&key) {
                                view.vocab.templates.insert(key.clone());
                            }
                            cx.notify();
                        },
                    ));
                }
                panel.when(!self.data.templates.is_empty(), |node| {
                    node.child(
                        self.label(self.t("vocab.newWordTemplates"))
                            .mt(px(4. * s))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(items)
                })
            }
            Editor::Import(_) => {
                let active_mode = if self.vocab.file_name.is_none()
                    && !self.vocab.reading_file
                    && !self.vocab.file_error
                {
                    usize::from(self.vocab.json)
                } else {
                    2
                };
                let mut tabs = self.segmented_track();
                for (mode, label) in [
                    (0, "vocabGroups.paste"),
                    (1, "vocabGroups.json"),
                    (2, "vocabGroups.file"),
                ] {
                    tabs = tabs.child(self.segmented_option(
                        label,
                        self.t(label),
                        None,
                        mode == active_mode,
                        true,
                        cx,
                        move |view, _, cx| {
                            if mode == 2 {
                                view.open_word_file(cx);
                            } else {
                                if view.pending {
                                    return;
                                }
                                view.vocab.cancel_file();
                                view.notice = None;
                                view.vocab.json = mode == 1;
                                cx.notify();
                            }
                        },
                    ));
                }
                panel = panel.child(tabs);
                if self.vocab.reading_file {
                    return panel.child(self.label(self.t("common.loading")));
                }
                if self.vocab.file_error {
                    return panel.child(self.empty_state_row(
                        EmptyStateKind::Failed,
                        self.t("vocabGroups.invalidFile"),
                        None,
                    ));
                }
                if let Some(sheet) = self.vocab.sheets.get(self.vocab.sheet) {
                    panel = panel.when_some(self.vocab.file_name.clone(), |panel, name| {
                        panel.child(self.pill(name, PillTone::Default, PillSize::Md))
                    });
                    if self.vocab.sheets.len() > 1 {
                        let mut sheets = self.row().id("import-sheets").overflow_x_scroll();
                        for (index, item) in self.vocab.sheets.iter().enumerate() {
                            sheets = sheets.child(self.ol_button(
                                ("sheet", index),
                                item.name.clone(),
                                if index == self.vocab.sheet {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.select_sheet(index);
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
                        }
                        panel = panel
                            .child(self.label(self.t("vocabGroups.sheet")))
                            .child(sheets);
                    }
                    if !sheet.columns.is_empty() {
                        let mut columns = self.row().id("columns").overflow_x_scroll();
                        for (&i, cells) in &sheet.columns {
                            let mut title = self
                                .t("vocabGroups.columnNumber")
                                .replace("{{number}}", &(i + 1).to_string());
                            if let Some((0, header)) = cells.first() {
                                let label = header.trim().chars().take(32).collect::<String>();
                                if !label.is_empty() {
                                    title.push_str(&format!(" · {label}"));
                                }
                            }
                            columns = columns.child(self.ol_button(
                                ("column", i),
                                title,
                                if i == self.vocab.column {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.column = i;
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
                        }
                        panel = panel
                            .child(self.label(self.t("vocabGroups.column")))
                            .child(columns)
                            .child(self.ol_button(
                                "skip-header",
                                self.t("vocabGroups.skipHeader"),
                                if self.vocab.skip_header {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.skip_header ^= true;
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
                    }
                } else {
                    panel = panel.child(self.text_field(input).multiline(165.));
                }
                match self.import_words(&input.read(cx).value()) {
                    Ok((words, skipped)) => panel
                        .child(
                            self.label(
                                words
                                    .iter()
                                    .take(8)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            )
                            .line_clamp(2),
                        )
                        .child(
                            self.label(
                                self.t("vocabGroups.importSummary")
                                    .replace("{{added}}", &words.len().to_string())
                                    .replace("{{skipped}}", &skipped.to_string()),
                            ),
                        ),
                    Err(key) => panel.child(self.label(self.t(key))),
                }
            }
        }
    }

    fn import_words(&self, source: &str) -> Result<(Vec<String>, usize), &'static str> {
        if self.vocab.reading_file {
            return Err("common.loading");
        }
        if self.vocab.file_error {
            return Err("vocabGroups.invalidFile");
        }
        let mut existing = self
            .data
            .words
            .iter()
            .map(|word| word.phrase.trim().to_lowercase())
            .collect::<HashSet<_>>();
        let mut words = Vec::new();
        let mut add = |line: &str| {
            let phrase = line.trim();
            if !phrase.is_empty()
                && !phrase.contains(['\r', '\n'])
                && existing.insert(phrase.to_lowercase())
            {
                words.push(phrase.to_owned());
            }
        };
        let count = if let Some(sheet) = self.vocab.sheets.get(self.vocab.sheet) {
            for text in sheet.values(self.vocab.column, self.vocab.skip_header) {
                add(text);
            }
            sheet
                .row_count
                .saturating_sub(usize::from(self.vocab.skip_header))
        } else if self.vocab.json {
            if source.trim().is_empty() {
                return Ok((Vec::new(), 0));
            }
            let values = serde_json::from_str::<Vec<String>>(source)
                .map_err(|_| "vocabGroups.invalidJson")?;
            for value in &values {
                add(value);
            }
            values.len()
        } else {
            if source.contains('\t') {
                return Err("vocabGroups.invalidPaste");
            }
            let mut count = 0;
            for line in source.lines() {
                add(line);
                count += 1;
            }
            count
        };
        let skipped = count.saturating_sub(words.len());
        Ok((words, skipped))
    }

    fn open_word_file(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("vocabGroups.file").into()),
        });
        self.vocab.file_request = self.vocab.file_request.wrapping_add(1);
        let request = self.vocab.file_request;
        let field = self.dialog_field.clone();
        self.vocab.reading_file = true;
        self.notice = None;
        cx.notify();
        let read = tokio::spawn(async move {
            let Some(path) = prompt.await??.and_then(|mut files| files.pop()) else {
                return Ok::<_, anyhow::Error>(None);
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let sheets = tokio::task::spawn_blocking(move || import::read_file(&path)).await??;
            Ok(Some((name, sheets)))
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                if field != view.dialog_field || request != view.vocab.file_request {
                    return;
                }
                view.vocab.reading_file = false;
                match result {
                    Ok(Ok(Some((name, sheets)))) => {
                        view.vocab.file_error = false;
                        view.vocab.file_name = Some(name);
                        view.vocab.sheets = sheets;
                        view.vocab.select_sheet(0);
                        view.vocab.skip_header = false;
                        view.notice = None;
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        view.vocab.cancel_file();
                        view.vocab.file_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_words(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let words = self
            .data
            .words
            .iter()
            .map(|w| w.phrase.clone())
            .collect::<Vec<_>>();
        let config = self.backend.config();
        let prompt = cx.prompt_for_new_path(
            config.home_dir.as_deref().unwrap_or(&config.data_dir),
            Some("OpenLess.json"),
        );
        self.perform(cx, async move {
            use std::io::Write;
            let Some(path) = prompt.await?? else {
                return Ok(());
            };
            let content = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_lowercase()
                .as_str()
            {
                "csv" => words
                    .iter()
                    .map(|word| format!("\"{}\"\r\n", word.replace('"', "\"\"")))
                    .collect::<String>(),
                "txt" => words.join("\n"),
                _ => serde_json::to_string_pretty(&words)?,
            };
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&path)?;
            if let Err(error) = file
                .write_all(content.as_bytes())
                .and_then(|_| file.sync_all())
            {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err(error.into());
            }
            Ok(())
        });
    }

    pub(in crate::desktop) fn save_dictionary(
        &mut self,
        editor: Editor,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let extra = self
            .vocab
            .extra
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default();
        let backend = self.backend.clone();
        if matches!(editor, Editor::Import(_)) && (self.vocab.reading_file || self.vocab.file_error)
        {
            return;
        }
        let value = if matches!(editor, Editor::Import(_)) {
            value
        } else {
            value.trim().to_owned()
        };
        let mut phrases = Vec::new();
        let reenable_existing =
            matches!(editor, Editor::Add(None)) && !self.vocab.templates.is_empty();
        match &editor {
            Editor::Add(_) => {
                if !value.is_empty() {
                    phrases.push(value.clone());
                }
                for preset in &self.data.templates {
                    if self.vocab.templates.contains(&preset.id) {
                        phrases.extend(preset.phrases.clone());
                    }
                }
            }
            Editor::Import(_) => match self.import_words(&value) {
                Ok((words, _)) => phrases = words,
                Err(key) => {
                    self.notice = Some(self.t(key));
                    cx.notify();
                    return;
                }
            },
            _ => {}
        }
        if (matches!(editor, Editor::Add(_) | Editor::Import(_)) && phrases.is_empty())
            || (matches!(editor, Editor::Group(_) | Editor::Word(..)) && value.is_empty())
        {
            self.notice = Some(self.t("vocab.editEmpty"));
            cx.notify();
            return;
        }
        let failure = self.t("common.operationFailed");
        if !editor.deleting() {
            self.pending_toast = Some(self.t("common.saved"));
        }
        self.perform(cx, async move {
            match editor {
                Editor::Add(group) | Editor::Import(group) => {
                    if group.is_none() && reenable_existing {
                        let targets: HashSet<String> =
                            phrases.iter().map(|p| p.trim().to_lowercase()).collect();
                        for item in backend.list_vocabulary()? {
                            if !item.enabled
                                && targets.contains(&item.phrase.trim().to_lowercase())
                            {
                                backend.set_vocabulary_enabled(&item.id, true)?;
                            }
                        }
                    }
                    backend.append_vocabulary_phrases(group.as_deref(), phrases)?;
                }
                Editor::Word(None, id, _) => backend.update_vocabulary_phrase(&id, value)?,
                Editor::Word(Some(group), _, original) => {
                    let mut draft = group.clone();
                    let Some(phrase) = draft.phrases.iter_mut().find(|phrase| **phrase == original)
                    else {
                        anyhow::bail!("{failure}");
                    };
                    *phrase = value;
                    backend.write_vocabulary_group(Some(group), draft)?;
                }
                Editor::Remove(Some(group), ids) => {
                    let mut draft = group.clone();
                    draft.phrases.retain(|phrase| !ids.contains(phrase));
                    backend.write_vocabulary_group(Some(group), draft)?;
                }
                Editor::Remove(None, ids) => {
                    for item in backend.list_vocabulary()? {
                        if ids.contains(&item.id) {
                            backend.remove_vocabulary(&item.id)?;
                        }
                    }
                }
                Editor::Group(group) => {
                    let id = group
                        .as_ref()
                        .map(|g| g.id.clone())
                        .unwrap_or_else(|| format!("user-{}", uuid::Uuid::new_v4()));
                    let draft = VocabPreset {
                        id,
                        name: value,
                        phrases: extra.lines().map(str::to_owned).collect(),
                    };
                    let creating = group.is_none();
                    let saved = backend.write_vocabulary_group(group, draft)?;
                    if creating {
                        backend.set_active_vocabulary_group(Some(&saved.id))?;
                    }
                }
                Editor::DeleteGroup(group) => {
                    let mut store = backend.list_vocabulary_presets()?;
                    anyhow::ensure!(store.custom.contains(&group), "{failure}");
                    store.custom.retain(|g| g.id != group.id);
                    if backend.vocabulary_groups()?.0.as_ref() == Some(&group.id) {
                        backend.set_active_vocabulary_group(None)?;
                    }
                    backend.save_vocabulary_presets(&store)?;
                }
                Editor::Rule(rule) => {
                    backend.save_correction_rule(
                        Some(&rule.id),
                        value,
                        extra,
                        Some(rule.enabled),
                    )?;
                }
                Editor::RemoveRules(ids) => {
                    for id in ids {
                        backend.remove_correction_rule(&id)?;
                    }
                }
            }
            Ok(())
        });
    }
}
