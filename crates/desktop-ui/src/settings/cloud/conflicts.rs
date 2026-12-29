use super::*;

impl Workspace {
    pub(super) fn conflict_card(&self, cx: &Context<Self>) -> Div {
        let mut card = self.group_card("vaultSync.conflicts").gap(dp(12.));
        if self.settings.cloud.conflicts.is_empty() {
            return card.child(row().child(self.vault_button(
                "vaultSync.conflicts",
                cx,
                |s, _, cx| s.run_sync_command(Command::Conflicts, cx),
            )));
        }
        for (i, item) in self.settings.cloud.conflicts.iter().enumerate() {
            if !safe_conflict(item) {
                card = card.child(paragraph(
                    self.t("vaultSync.integrityError"),
                    13.,
                    self.p.red,
                ));
                continue;
            }
            card = card.child(
                paragraph(item.conflict_id.clone(), 13., self.p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            );
            if item.scope == SyncScope::Credentials {
                card = card.child(paragraph(
                    self.t("vaultSync.fingerprintHint"),
                    12.,
                    self.p.muted,
                ));
            }
            for (j, choice) in item.reviewed_versions.iter().enumerate() {
                let key = if choice.is_some() {
                    "vaultSync.confirm"
                } else {
                    "vaultSync.delete"
                };
                let versions = item.reviewed_versions.clone();
                let id = item.conflict_id.clone();
                let choice = choice.clone();
                card = card.child(
                    col()
                        .gap(dp(5.))
                        .when_some(choice.clone(), |d, text| {
                            d.child(paragraph(text, 13., self.p.text))
                        })
                        .child(
                            row().child(
                                self.p
                                    .button(
                                        SharedString::from(format!("conflict-{i}-{j}")),
                                        self.t(key),
                                    )
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        if let Some(current) = s.settings.cloud.conflicts.get(i)
                                            && current.conflict_id == id
                                            && current.reviewed_versions == versions
                                            && let Some(command) =
                                                Command::resolve(current, choice.clone())
                                        {
                                            s.run_sync_command(command, cx);
                                        }
                                    })),
                            ),
                        ),
                );
            }
        }
        card
    }
}
