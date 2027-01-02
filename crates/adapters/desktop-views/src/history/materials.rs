//! Material summaries carry no private payload. The active record owns one optional preview.
use super::*;
use openless_facade::dictation::MaterialKind;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Materials {
    owner: Option<(RecordId, Revision)>,
    items: Vec<HistoryMaterial>,
    preview: Option<Preview>,
}
struct Preview {
    request: u64,
    sequence: u32,
    image: Option<Arc<[u8]>>,
}
impl Desktop {
    fn material_owner(&self) -> Option<(RecordId, Revision)> {
        if !matches!(self.nav.page, Route::History | Route::Notes) {
            return None;
        }
        let id = self.history.selected[self.notes() as usize]?;
        self.history
            .records
            .iter()
            .find(|r| r.id == id)
            .map(|r| (id, r.revision))
    }
    pub(super) fn read_materials(&mut self) {
        let owner = self.material_owner();
        if self.history.materials.owner != owner {
            self.close_material();
            self.history.materials = Default::default();
        }
        let Some((record, expected_revision)) = owner else {
            return;
        };
        self.query(
            move || SnapshotRequest::RecordMaterials {
                record,
                expected_revision,
            },
            move |d, p| {
                let Projection::RecordMaterials {
                    record,
                    revision,
                    items,
                } = p
                else {
                    return;
                };
                if owner != Some((*record, *revision)) || owner != d.material_owner() {
                    return;
                }
                if let Some(preview) = &d.history.materials.preview
                    && !items
                        .iter()
                        .any(|item| item.sequence == preview.sequence && item.available)
                {
                    d.close_material()
                }
                d.history.materials.owner = owner;
                d.history.materials.items = items.clone();
            },
        )
    }
    pub(crate) fn close_material(&mut self) {
        self.history.materials.preview = None;
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.title == "history.copiedContent")
        {
            self.cancel_dialog()
        }
    }
    fn view_material(
        &mut self,
        record: RecordId,
        expected_revision: Revision,
        sequence: u32,
        label: String,
    ) {
        if self.material_owner() != Some((record, expected_revision)) {
            return;
        }
        let request = self.new_id();
        self.history.materials.preview = Some(Preview {
            request,
            sequence,
            image: None,
        });
        self.dialog_with_cancel(
            "history.copiedContent",
            move |d, u| {
                let heading = u.row(vec![
                    u.text(&label, 16., Weight::Semibold, u.p.ink).grow(),
                    u.icon("close-image", "common.close", "x", Self::cancel_dialog),
                ]);
                let image = d
                    .history
                    .materials
                    .preview
                    .as_ref()
                    .and_then(|p| p.image.as_ref())
                    .map_or_else(
                        || u.loading(),
                        |bytes| u.passive(&label, Kind::Png(bytes.clone())).grow(),
                    );
                vec![u.col(vec![heading, image]).grow().pad(20., 20.).gap(12.)]
            },
            |d| d.history.materials.preview = None,
        );
        self.present_as(DialogStyle::Preview {
            width: 780.,
            max_height: 720.,
        });
        self.start_tracked(
            Command::History(HistoryCommand::PreviewMaterial {
                record,
                expected_revision,
                sequence,
            }),
            move |d| {
                if d.history
                    .materials
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.request == request)
                {
                    d.close_material()
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.main_hidden || d.material_owner() != Some((record, expected_revision)) {
                    return;
                }
                let Some(preview) = &mut d.history.materials.preview else {
                    return;
                };
                if preview.request != request {
                    return;
                }
                match result {
                    Ok(OperationOutput::MaterialPreview(bytes)) => {
                        preview.image = Some(Arc::from(bytes.0.as_ref()))
                    }
                    Err(error) => {
                        d.close_material();
                        d.operation_error(error)
                    }
                    _ => {
                        d.close_material();
                        d.error("askTurnReference.askReferenceUnavailable")
                    }
                }
            },
        )
    }
    pub(super) fn material_bar(&self, u: &Ui, record: &DictationRecord) -> Option<Control> {
        let state = &self.history.materials;
        let (id, revision) = (record.id, record.revision);
        if state.owner != Some((id, revision)) || state.items.is_empty() {
            return None;
        }
        let mut items = vec![u.hint("history.copiedContent")];
        let mut image_index = 0;
        for entry in &state.items {
            let sequence = entry.sequence;
            if entry.kind != MaterialKind::Image {
                let key = match entry.kind {
                    MaterialKind::Text => "history.materialText",
                    MaterialKind::File => "history.materialFile",
                    MaterialKind::Directory => "history.materialFolder",
                    MaterialKind::Image => unreachable!(),
                };
                items.push(u.passive(u.t(key), Kind::Tag(Tone::Neutral)));
                continue;
            }
            image_index += 1;
            let label = u.fmt(
                "history.copiedImageLabel",
                &[("index", u.env.resources.image_index(image_index))],
            );
            if !entry.available {
                items.push(u.text(label, 12., Weight::Regular, u.p.muted));
                continue;
            }
            let title = label.clone();
            let preview = u
                .tap(
                    ("image", sequence),
                    u.fmt("history.previewCopiedImage", &[("label", label.clone())]),
                    Kind::ActionGroup(
                        Axis::Row,
                        vec![
                            u.glyph("image", 15., u.p.secondary),
                            u.text(&label, 13., Weight::Medium, u.p.text),
                        ],
                    ),
                    move |d| d.view_material(id, revision, sequence, title.clone()),
                )
                .align(Align::Center)
                .gap(5.)
                .height(28.);
            let remove = u.icon(
                ("delete-image", sequence),
                "history.deleteCopiedImage",
                "trash",
                move |d| {
                    d.confirm_with(
                        "history.deleteCopiedImage",
                        "history.confirmDeleteCopiedImage",
                        vec![("label", label.clone())],
                        move |d| {
                            if d.material_owner() == Some((id, revision)) {
                                d.submit(
                                    Command::History(HistoryCommand::RemoveMaterial {
                                        record: id,
                                        expected_revision: revision,
                                        sequence,
                                    }),
                                    |d, _, _| d.read_materials(),
                                )
                            }
                        },
                    );
                },
            );
            items.push(
                u.row(vec![preview, remove])
                    .gap(5.)
                    .pad(2., 7.)
                    .fill(u.p.surface)
                    .round(9.),
            );
        }
        Some(
            u.row(items)
                .gap(8.)
                .wrap()
                .style(|l| l.max_height = Some(120.)),
        )
    }
}
