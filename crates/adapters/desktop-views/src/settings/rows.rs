//! Settings own the compact, stacked and keyboard-accessible help presentations.
use super::*;
impl Desktop {
    pub(super) fn settings_rows(&self, u: &Ui, items: Vec<Control>) -> Control {
        let rows = items
            .into_iter()
            .map(|control| match control.kind {
                Kind::Dropdown { .. }
                | Kind::Toggle(_)
                | Kind::TextInput { .. }
                | Kind::Password { .. } => {
                    let title = control.label.clone();
                    let width = match control.kind {
                        Kind::Toggle(_) => 38.,
                        Kind::Dropdown { .. } => control.layout.width.unwrap_or(220.),
                        _ => 312.,
                    };
                    let hint = control.tooltip.clone();
                    self.setting_row(
                        u,
                        title,
                        hint,
                        control.width(width).style(|l| l.hide_label = true),
                    )
                }
                Kind::Button(_) => u.row(vec![control]).justify(Justify::End).pad(6., 0.),
                Kind::Text(_) => control.style(|l| {
                    l.padding[0] += 5.;
                    l.padding[2] += 5.;
                }),
                _ => control,
            })
            .collect();
        u.card(rows).gap(0.)
    }
    pub(super) fn setting_row(
        &self,
        u: &Ui,
        label: String,
        hint: Option<String>,
        control: Control,
    ) -> Control {
        let stacked = u.env.width < 830.
            || self
                .preferences()
                .is_some_and(|s| s.settings.desktop.stacked_row_layout);
        let available = (u.env.width - 314.).clamp(180., 1016.);
        let limit = if stacked { available } else { available * 0.67 };
        let mut caption = vec![u.text(&label, 14., Weight::Regular, u.p.text).line(19.5)];
        if let Some(message) = hint.filter(|d| !d.is_empty()) {
            let anchor = ("setting-help", control.id);
            let help_text = message.clone();
            caption.push(
                u.tap(
                    anchor,
                    &message,
                    Kind::ActionGroup(Axis::Row, vec![u.glyph("help", 14., u.p.muted)]),
                    move |d| {
                        let title = label.clone();
                        let hint = help_text.clone();
                        d.dialog("shell.footer.settings", move |_, u| {
                            vec![
                                u.row(vec![
                                    u.text(&title, 14., Weight::Semibold, u.p.ink).grow(),
                                    u.icon("close-help", "common.close", "x", Self::cancel_dialog),
                                ]),
                                u.text(&hint, 13., Weight::Regular, u.p.text).line(18.),
                            ]
                        });
                        d.present_as(DialogStyle::Popover {
                            anchor: identity(anchor),
                            width: 296.,
                        })
                    },
                )
                .tooltip(message)
                .size(20., 20.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(5.)
                .style(|l| l.hover = Some(u.p.hover)),
            );
        }
        let title = u.row(caption).gap(6.);
        let control = control.style(|l| l.max_width = Some(limit));
        let row = if stacked {
            u.col(vec![title, control]).gap(6.).align(Align::Start)
        } else {
            u.row(vec![title.grow(), control])
                .justify(Justify::Between)
                .gap(16.)
        };
        row.pad(8., 0.).style(|l| l.min_height = Some(49.))
    }
    pub(super) fn input_setting(
        &self,
        u: &Ui,
        field: Control,
        save: Control,
        help: Option<&str>,
    ) -> Control {
        let name = field.label.clone();
        let widget = u
            .row(vec![field.width(155.).style(|l| l.hide_label = true), save])
            .gap(8.);
        self.setting_row(u, name, help.map(|s| u.t(s)), widget)
    }
}
