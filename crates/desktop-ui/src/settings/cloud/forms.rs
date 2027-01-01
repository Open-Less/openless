use super::*;
pub(super) use workflow::Form;
use workflow::InputError;

impl Workspace {
    pub(super) fn sync_form(&mut self, form: Form, w: &mut Window, cx: &mut Context<Self>) {
        let binding = if matches!(form, Form::Recover) {
            let Ok(status) = self.desktop.core.sync_status() else {
                return self.problem(self.t("vaultSync.storageError"), cx);
            };
            status.device_id.is_some().then_some(status)
        } else {
            None
        };
        let reconnect = binding.is_some();
        let field = |key: &str| Field::new(self.t(key), "");
        let pass = || field("vaultSync.passphrase").secret();
        let (title, hint, submit, fields) = match form {
            Form::Custom => (
                "vaultSync.custom",
                "vaultSync.customHint",
                "vaultSync.test",
                vec![
                    field("vaultSync.url").placeholder("https://"),
                    field("vaultSync.username"),
                    field("vaultSync.password").secret(),
                ],
            ),
            Form::Create => (
                "vaultSync.create",
                "vaultSync.createHint",
                "vaultSync.create",
                vec![pass()],
            ),
            Form::Pair => (
                "vaultSync.pair",
                "vaultSync.pairHint",
                "vaultSync.newRequest",
                vec![
                    field("vaultSync.address").lines(2),
                    field("vaultSync.pin").lines(2),
                ],
            ),
            Form::Approve => (
                "vaultSync.approve",
                "vaultSync.verify",
                "vaultSync.approve",
                vec![
                    field("vaultSync.request").lines(3),
                    field("vaultSync.fingerprint"),
                ],
            ),
            Form::Enroll => (
                "vaultSync.enroll",
                "vaultSync.sendRequest",
                "vaultSync.enroll",
                vec![field("vaultSync.receipt").lines(3), pass()],
            ),
            Form::Recover => (
                "vaultSync.recover",
                if reconnect {
                    "vaultSync.reconnectHint"
                } else {
                    "vaultSync.noAnchor"
                },
                if reconnect {
                    "vaultSync.checkAndDisconnect"
                } else {
                    "vaultSync.recover"
                },
                vec![
                    field("vaultSync.phrase").secret(),
                    field("vaultSync.optionalReceipt").lines(2),
                    pass(),
                ],
            ),
            Form::Unlock => (
                "vaultSync.unlock",
                "vaultSync.locked",
                "vaultSync.unlock",
                vec![field("vaultSync.old").secret()],
            ),
            Form::Change => (
                "vaultSync.change",
                "vaultSync.changeHint",
                "vaultSync.change",
                vec![field("vaultSync.old").secret(), pass()],
            ),
        };
        self.dialog(
            DialogSpec::new(self.t(title), self.t(hint), self.t(submit))
                .fields(fields)
                .width(570.)
                .destructive(reconnect),
            w,
            cx,
            move |s, values, _, cx| match form.command(values) {
                Ok(command) => s.run_sync_command(command.for_binding(binding.as_ref()), cx),
                Err(error) => s.problem(
                    s.t(match error {
                        InputError::MissingField => "vaultSync.failed",
                        InputError::InvalidWebDav => "vaultSync.davError",
                        InputError::VerificationRequired => "vaultSync.verify",
                        InputError::InvalidPhrase => "vaultSync.invalidPhrase",
                        InputError::InvalidPassphrase => "vaultSync.invalidPassphrase",
                    }),
                    cx,
                ),
            },
        );
    }
}
