use super::*;

impl Desktop {
    pub(crate) fn request_quit(&mut self) {
        if self.quitting {
            return;
        }
        if self.main_hidden && self.main_close_blocked() && !self.style_submitting() {
            self.effects.push(Effect::ShowMain);
        }
        self.guard_editor_exit(|d| {
            // ShuttingDown is visible while recovery and worker draining are still pending.
            d.quitting = true;
            d.start_tracked(
                Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)),
                |d| d.quitting = false,
                |_, _| {},
                |d, _, result| match result {
                    Ok(OperationOutput::Completed) => d.effects.push(Effect::Quit),
                    Err(error) => {
                        d.quitting = false;
                        d.operation_error(error)
                    }
                    _ => {
                        d.quitting = false;
                        d.operation_error(OperationError::InvalidInput)
                    }
                },
            )
        })
    }
    pub(crate) fn tray(&self, u: &Ui) -> Vec<MenuItem> {
        let submenu = |key: &str, children: Vec<MenuItem>| MenuItem {
            id: identity(key),
            label: u.t(key),
            checked: false,
            enabled: true,
            children,
        };
        let mut menu = vec![];
        if let Some(library) = &self.library
            && !library.styles.is_empty()
        {
            let revision = library.revision;
            let items = library
                .styles
                .iter()
                .map(|p| {
                    let id = p.id;
                    u.menu(
                        ("style", id),
                        p.document.name.clone(),
                        Some(id) == library.active_style,
                        move |d| d.select_style(revision, Some(id), false),
                    )
                })
                .collect();
            menu.push(submenu("desktop.trayStyle", items));
        }
        menu.push(u.menu("show", u.t("desktop.showMain"), false, |d| {
            d.lifecycle(LifecycleCommand::Dispatch(CliIntent::ShowMain))
        }));
        let input = self
            .preferences()
            .and_then(|s| s.settings.capture.microphone.as_ref());
        let mut devices = vec![u.menu(
            "default",
            u.t("settings.recording.microphoneDefault"),
            !self.microphones.iter().any(|m| Some(&m.id) == input),
            |d| d.choose_microphone(None),
        )];
        let access = self
            .permissions
            .iter()
            .find(|(p, _)| *p == lifecycle::Permission::Microphone)
            .map(|(_, v)| *v);
        let denied = matches!(
            access,
            Some(
                lifecycle::PermissionStatus::Denied
                    | lifecycle::PermissionStatus::PromptRequired
                    | lifecycle::PermissionStatus::Restricted
            )
        );
        for microphone in self.microphones.iter().filter(|_| !denied) {
            let id = microphone.id.clone();
            devices.push(u.menu(
                ("device", &microphone.id),
                if microphone.is_default {
                    format!(
                        "{} ({})",
                        microphone.name,
                        u.t("settings.recording.microphoneSystemDefault")
                    )
                } else {
                    microphone.name.clone()
                },
                Some(&id) == input,
                move |d| d.choose_microphone(Some(id.clone())),
            ))
        }
        if self.microphones.is_empty() || denied {
            let key = if denied {
                "emptyStates.noAccess.micDeniedTitle"
            } else if !self.microphones_checked {
                "emptyStates.noAccess.micCheckingTitle"
            } else if access.is_none() {
                "settings.permissions.indeterminate"
            } else {
                "emptyStates.noAccess.micMissingTitle"
            };
            devices.push(MenuItem {
                id: identity("no-input"),
                label: u.t(key),
                checked: false,
                enabled: false,
                children: vec![],
            })
        }
        menu.push(submenu("desktop.trayMic", devices));
        menu.push(
            u.menu("settings", u.t("shell.footer.settings"), false, |d| {
                d.go(Route::Settings);
                d.lifecycle(LifecycleCommand::Dispatch(CliIntent::OpenSettings))
            }),
        );
        menu.push(u.menu("quit", u.t("desktop.quit"), false, Self::request_quit));
        menu
    }
}
