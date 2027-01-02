use super::*;
use crate::{Picker, runtime::page};
use openless_facade::providers::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Library {
    models: Vec<LocalModel>,
    location: Option<LocationId>,
    default_location: Option<LocationId>,
    info: Option<LocalModelDetails>,
    inspect: Option<u64>,
    testing: Option<(u64, InstalledModel)>,
    result: Option<LocalModelTest>,
    details: Option<LocalModelId>,
    next: Option<PageCursor>,
    mirrors: BTreeMap<String, ModelMirrorId>,
    downloads: BTreeMap<OperationId, (LocalModelId, LocalModelEvent)>,
}
impl Desktop {
    pub(crate) fn models_visible(&self) -> bool {
        self.nav.page == Page::Settings && self.settings.section == Models
    }
    pub(crate) fn read_models(&mut self, cursor: Option<PageCursor>) {
        let append = cursor.is_some();
        self.query(
            move || SnapshotRequest::LocalModels(page(cursor.clone())),
            move |d, p| {
                if let Projection::LocalModels(catalog) = p {
                    let state = &mut d.settings.models;
                    if !append {
                        state.models.clear()
                    }
                    if state.location != Some(catalog.location) {
                        state.info = None;
                        state.testing = None;
                        state.result = None;
                        state.details = None;
                        state.inspect = None;
                    }
                    state.location = Some(catalog.location);
                    state.default_location = Some(catalog.default_location);
                    state.next = catalog.models.next.clone();
                    state.models.extend_from_slice(&catalog.models.items)
                }
            },
        )
    }
    pub(crate) fn model_progress(&mut self, operation: OperationId, update: LocalModelEvent) {
        if let Some((_, progress)) = self.settings.models.downloads.get_mut(&operation) {
            *progress = update
        }
    }
    pub(crate) fn move_models(&mut self, destination: LocationId, label: String) {
        self.confirm_with(
            "localAsr.storageTitle",
            "localAsr.storageChangeConfirm",
            vec![("path", label)],
            move |d| d.model_command(LocalModelChange::Relocate { destination }),
        );
    }
    fn model_command(&mut self, change: LocalModelChange) {
        self.command(Command::Providers(ProviderCommand::ChangeLocalModel(
            change,
        )))
    }
    fn download(&mut self, model: LocalModelId) {
        let mirror = self.settings.models.mirrors.get(&model.0).cloned();
        self.install(model, mirror);
    }
    pub(super) fn install(&mut self, model: LocalModelId, mirror: Option<ModelMirrorId>) {
        let change = LocalModelChange::Install {
            model: model.clone(),
            mirror,
        };
        self.start(
            Command::Providers(ProviderCommand::ChangeLocalModel(change)),
            move |d, id| {
                d.settings.models.downloads.insert(
                    id,
                    (
                        model,
                        LocalModelEvent::Downloading {
                            received_bytes: 0,
                            total_bytes: None,
                        },
                    ),
                );
            },
            |d, id, result| {
                if d.settings
                    .models
                    .downloads
                    .remove(&id)
                    .is_some_and(|(model, _)| model.0 == WAKE_MODEL_ID)
                {
                    d.read_standby();
                }
                match result {
                    Ok(_) => d.notice("desktop.modelDownloadedTitle"),
                    Err(error) => d.operation_error(error),
                }
            },
        )
    }
    pub(super) fn model_status(&self, u: &Ui, model: &LocalModelId) -> Option<[Control; 2]> {
        let (&operation, (_, progress)) = self
            .settings
            .models
            .downloads
            .iter()
            .find(|(_, v)| v.0 == *model)?;
        let status = match progress {
            LocalModelEvent::Downloading {
                received_bytes,
                total_bytes,
            } => {
                let fraction = total_bytes.filter(|v| *v > 0).map_or(0, |v| {
                    ((u128::from(*received_bytes) * 1000 / u128::from(v)).min(1000)) as u16
                });
                u.passive(
                    u.count("localAsr.downloading", received_bytes),
                    Kind::Meter(vec![fraction]),
                )
                .height(20.)
            }
            LocalModelEvent::Verifying => u.hint("localAsr.sherpaEngineVerifying"),
            LocalModelEvent::Complete => u.hint("localAsr.downloadedBadge"),
        };
        Some([
            status,
            u.tap(
                ("cancel", &model.0),
                u.t("localAsr.cancelDownload"),
                Kind::Button(Button::Secondary),
                move |d| d.command(Command::Cancel(operation)),
            ),
        ])
    }
    fn select_local(&mut self, model: LocalModelId) {
        if let Some(providers) = &self.providers {
            self.command(Command::Providers(ProviderCommand::ActivateLocal {
                expected_revision: providers.configuration.revision,
                model,
            }));
        }
    }
    fn status_badge(u: &Ui, key: &str, tint: u32) -> Control {
        u.text(u.t(key), 12., Weight::Medium, tint)
            .pad(3., 8.)
            .round(8.)
            .fill(u.p.subtle)
    }
    fn model_size(u: &Ui, bytes: Option<u64>) -> String {
        let Some(n) = bytes else {
            return u.t("localAsr.sizeUnknown");
        };
        let (factor, unit) = match n {
            0..1024 => return format!("{n} B"),
            1024..1_048_576 => (1024., "KB"),
            1_048_576..1_073_741_824 => (1_048_576., "MB"),
            _ => (1_073_741_824., "GB"),
        };
        format!("{} {unit}", u.env.resources.decimal(n as f64 / factor))
    }
    fn model_heading(&self, u: &Ui, model: &LocalModel) -> Control {
        let size = Self::model_size(u, model.download_size);
        let languages = model
            .languages
            .iter()
            .map(|l| l.0.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let subtitle = [model.family.as_str(), &size, &languages]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        let mut row = vec![
            u.col(vec![
                u.text(&model.name, 14., Weight::Semibold, u.p.ink),
                u.text(subtitle, 12., Weight::Regular, u.p.muted)
                    .typography(|t| t.tabular = true),
            ])
            .gap(5.)
            .grow(),
        ];
        if self.model_selected(&model.id) {
            row.push(Self::status_badge(u, "localAsr.activeBadge", u.p.blue));
        }
        let (status, ink) = if model.installed.is_some() {
            ("localAsr.downloadedBadge", u.p.green)
        } else {
            ("localAsr.notDownloadedBadge", u.p.muted)
        };
        row.push(Self::status_badge(u, status, ink));
        let id = model.id.clone();
        row.push(u.icon(
            ("model-details", &model.id.0),
            "localAsr.detailsTitle",
            "info",
            move |d| d.inspect_local(id.clone()),
        ));
        u.row(row).gap(8.)
    }
    fn inspect_local(&mut self, model: LocalModelId) {
        let request = self.new_id();
        let state = &mut self.settings.models;
        state.inspect = None;
        state.info = None;
        if state.details.as_ref() == Some(&model) {
            state.details = None;
            return;
        }
        state.details = Some(model.clone());
        state.inspect = Some(request);
        self.start_tracked(
            Command::Providers(ProviderCommand::InspectLocal(model.clone())),
            move |d| {
                if d.settings.models.inspect == Some(request) {
                    d.settings.models.inspect = None
                }
            },
            |_, _| {},
            move |d, _, result| {
                let state = &mut d.settings.models;
                if state.inspect != Some(request) {
                    return;
                }
                state.inspect = None;
                match result {
                    Ok(OperationOutput::LocalModelDetails(details)) if details.model == model => {
                        state.info = Some(details)
                    }
                    Err(error) => d.operation_error(error),
                    _ => {}
                }
            },
        )
    }
    fn test_installed(&mut self, installed: InstalledModel) {
        let request = self.new_id();
        self.settings.models.result = None;
        self.settings.models.testing = Some((request, installed.clone()));
        self.start_tracked(
            Command::Providers(ProviderCommand::TestLocal(installed.clone())),
            move |d| {
                if d.settings
                    .models
                    .testing
                    .as_ref()
                    .is_some_and(|v| v.0 == request)
                {
                    d.settings.models.testing = None
                }
            },
            |_, _| {},
            move |d, _, result| {
                let state = &mut d.settings.models;
                if state.testing.as_ref().is_none_or(|v| v.0 != request) {
                    return;
                }
                state.testing = None;
                match result {
                    Ok(OperationOutput::LocalModelTest(test)) if test.model == installed => {
                        state.result = Some(test)
                    }
                    Err(error) => d.operation_error(error),
                    _ => {}
                }
            },
        )
    }
    fn installation_details(&self, u: &Ui, model: &LocalModel) -> Control {
        let state = &self.settings.models;
        let mut rows = vec![
            u.document(&model.id.0),
            u.text(&model.version, 12., Weight::Regular, u.p.muted)
                .typography(|t| t.mono = true),
        ];
        if state.inspect.is_some() {
            rows.push(u.loading())
        } else if let Some(info) = &state.info {
            if let Some(repo) = &info.repository {
                rows.push(u.document(repo))
            }
            if let Some(card) = &info.card {
                rows.push(u.text(
                    card.description.chars().take(3600).collect::<String>(),
                    12.,
                    Weight::Regular,
                    u.p.secondary,
                ));
                rows.push(u.number(
                    format!("↓ {}    ♡ {}", card.downloads, card.likes),
                    12.,
                    Weight::Regular,
                    u.p.muted,
                ));
            } else {
                rows.push(u.hint("localAsr.hfCardFailed"))
            }
            if !info.files.is_empty() {
                let files = info
                    .files
                    .iter()
                    .map(|file| {
                        u.row(vec![
                            u.text(&file.path, 12., Weight::Regular, u.p.ink)
                                .lines(1)
                                .grow(),
                            u.number(
                                Self::model_size(u, Some(file.size_bytes)),
                                12.,
                                Weight::Regular,
                                u.p.muted,
                            ),
                        ])
                        .height(27.)
                    })
                    .collect();
                rows.push(
                    u.col(files)
                        .gap(0.)
                        .scroll(("model-files", &model.id.0))
                        .height((info.files.len() as f32 * 27.).min(156.))
                        .style(|l| l.grow = false),
                )
            }
        } else {
            rows.push(u.hint("localAsr.hfCardFailed"))
        }
        u.col(rows).gap(8.)
    }
    fn test_report(u: &Ui, result: &LocalModelTest) -> Control {
        let seconds = |n: u64| u.env.resources.decimal(n as f64 / 1000.);
        let timing = u.fmt(
            "localAsr.testStats",
            &[
                ("audio", seconds(result.audio_ms)),
                ("load", seconds(result.load_ms)),
                ("transcribe", seconds(result.transcribe_ms)),
                ("backend", result.backend.clone()),
            ],
        );
        u.col(vec![
            u.row(vec![
                u.hint("localAsr.testExpected"),
                u.text(&result.expected_text, 13., Weight::Regular, u.p.secondary)
                    .grow(),
            ]),
            u.row(vec![
                u.label("localAsr.testActual"),
                u.text(&result.transcribed_text, 13., Weight::Regular, u.p.ink)
                    .grow(),
            ]),
            u.text(timing, 12., Weight::Regular, u.p.secondary)
                .typography(|t| t.tabular = true),
        ])
        .gap(8.)
    }
    fn model_selected(&self, id: &LocalModelId) -> bool {
        self.providers.as_ref().is_some_and(|p| {
            p.configuration.channels.iter().any(|c| {
                c.enabled && matches!(&c.target,ChannelTarget::LocalAsr{model} if model==id)
            })
        })
    }
    fn model_row(&self, u: &Ui, model: &LocalModel) -> Control {
        let state = &self.settings.models;
        let mut row = vec![self.model_heading(u, model)];
        if state.details.as_ref() == Some(&model.id) {
            row.push(self.installation_details(u, model));
        }
        let mut actions = vec![];
        if let Some([display, cancel]) = self.model_status(u, &model.id) {
            row.push(display);
            actions.push(cancel);
        } else if let Some(installed) = &model.installed {
            let location = installed.location;
            actions.push(u.icon(
                ("open-local", &model.id.0),
                "localAsr.revealDir",
                "folder",
                move |d| d.effects.push(Effect::Reveal(location)),
            ));
            let remove_name = model.name.clone();
            let installed = installed.clone();
            actions.push(u.tap(
                ("remove", &model.id.0),
                u.t("localAsr.delete"),
                Kind::Button(Button::Destructive),
                move |d| {
                    let generation = installed.clone();
                    d.confirm_with(
                        "localAsr.delete",
                        "localAsr.deleteConfirm",
                        vec![("name", remove_name.clone())],
                        move |d| d.model_command(LocalModelChange::Remove(generation.clone())),
                    )
                },
            ));
            if let Some(result) = state
                .result
                .as_ref()
                .filter(|r| Some(&r.model) == model.installed.as_ref())
            {
                row.push(Self::test_report(u, result))
            }
            if let Some(installed) = model.installed.clone() {
                let busy = state.testing.as_ref().is_some_and(|v| v.1 == installed);
                actions.push(
                    u.tap(
                        ("test", &model.id.0),
                        u.t(if busy {
                            "common.loading"
                        } else {
                            "localAsr.test"
                        }),
                        Kind::Button(Button::Secondary),
                        move |d| d.test_installed(installed.clone()),
                    )
                    .active_if(state.testing.is_none()),
                );
            }
            if !self.model_selected(&model.id) {
                let id = model.id.clone();
                actions.push(u.tap(
                    ("set", &model.id.0),
                    u.t("localAsr.setActive"),
                    Kind::Button(Button::Secondary),
                    move |d| d.select_local(id.clone()),
                ));
            }
        } else {
            if !model.mirrors.is_empty() {
                let key = model.id.0.clone();
                let choices = model
                    .mirrors
                    .iter()
                    .map(|m| (m.id.clone(), m.label.clone()))
                    .collect();
                let selected = model
                    .mirrors
                    .iter()
                    .position(|m| Some(&m.id) == state.mirrors.get(&key));
                actions.push(
                    u.choice(
                        ("mirror", &model.id.0),
                        "localAsr.mirrorLabel",
                        choices,
                        selected,
                        move |d, v| {
                            d.settings.models.mirrors.insert(key.clone(), v);
                        },
                    )
                    .width(190.)
                    .style(|l| l.hide_label = true),
                );
            }
            let id = model.id.clone();
            actions.push(u.tap(
                ("download", &model.id.0),
                u.t("localAsr.download"),
                Kind::Button(Button::Secondary),
                move |d| d.download(id.clone()),
            ));
        }
        row.push(u.row(actions).gap(6.).wrap().justify(Justify::End));
        u.col(row).gap(9.).style(|l| l.padding = [12., 0., 4., 0.])
    }
    fn model_storage(&self, u: &Ui, location: LocationId) -> Control {
        let mut actions = vec![
            u.button("localAsr.storageChoose", Button::Secondary, |d| {
                d.effects.push(Effect::Pick(Picker::ModelDirectory))
            }),
            u.button("localAsr.storageReveal", Button::Secondary, move |d| {
                d.effects.push(Effect::Reveal(location))
            }),
        ];
        let mut rows = vec![
            u.heading("localAsr.storageTitle"),
            u.hint("localAsr.storageDesc"),
        ];
        if let Some(label) = u.env.resources.location_label(location) {
            rows.push(u.row(vec![
                u.label("localAsr.storageModelsRoot"),
                u.document(label).grow(),
            ]));
        }
        if let Some(destination) = self.settings.models.default_location {
            let label = u
                .env
                .resources
                .location_label(location)
                .unwrap_or_else(|| u.t("localAsr.storageModelsRoot"));
            actions.insert(
                1,
                u.button("localAsr.storageReset", Button::Secondary, move |d| {
                    d.confirm_with(
                        "localAsr.storageReset",
                        "localAsr.storageResetConfirm",
                        vec![("path", label.clone())],
                        move |d| d.model_command(LocalModelChange::Relocate { destination }),
                    )
                })
                .active_if(location != destination),
            );
        }
        rows.push(u.row(actions).gap(6.).wrap().justify(Justify::End));
        u.card(rows)
    }
    pub(super) fn local_models(&self, u: &Ui) -> Vec<Control> {
        let state = &self.settings.models;
        let mut body = vec![];
        if let Some(config) = &self.providers {
            body.push(u.card(vec![
                u.toggle(
                    "settings.advanced.localAsrFallbackLabel",
                    config.configuration.local_asr_backup,
                    |d, v| d.change_configuration(|p| p.local_asr_backup = v),
                ),
                u.hint("settings.advanced.localAsrFallbackDesc"),
            ]));
        }
        if let Some(location) = state.location {
            body.push(self.model_storage(u, location))
        } else {
            body.push(u.loading());
            return body;
        }
        if state.models.is_empty() {
            body.push(u.empty(
                "emptyStates.firstUse.localModelsTitle",
                "emptyStates.firstUse.localModelsDesc",
            ));
        } else {
            let mut rows = vec![
                u.heading("localAsr.catalogTitle")
                    .style(|l| l.padding[2] = 12.),
            ];
            for model in &state.models {
                rows.push(u.divider());
                rows.push(self.model_row(u, model));
            }
            if let Some(next) = state.next.clone() {
                rows.push(u.button("nav.more", Button::Ghost, move |d| {
                    d.read_models(Some(next.clone()))
                }))
            }
            body.push(u.card(rows).gap(0.));
        }
        body
    }
}
