use super::*;

#[derive(Clone, Copy)]
pub(super) enum Form {
    Custom,
    Create,
    Pair,
    Enroll,
    Approve,
    Recover,
    Unlock,
    Change,
}

fn optional(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn passphrase(value: String) -> Result<Option<String>, &'static str> {
    if !value.is_empty() && !(12..=512).contains(&value.len()) {
        return Err("vaultSync.invalidPassphrase");
    }
    Ok(optional(value))
}

impl Form {
    pub fn command(self, values: Vec<String>) -> Result<Command, &'static str> {
        let mut values = values.into_iter();
        let mut next = || values.next().ok_or("vaultSync.failed");
        Ok(match self {
            Self::Custom => {
                Command::Probe(WebDav::new(next()?, next()?, next()?).ok_or("vaultSync.davError")?)
            }
            Self::Create => Command::Create(passphrase(next()?)?),
            Self::Pair => Command::Pair(next()?, next()?),
            Self::Enroll => Command::Enroll(next()?, passphrase(next()?)?),
            Self::Approve => {
                let request = next()?;
                let fingerprint = next()?;
                if !full_fingerprint(&fingerprint) || request.is_empty() {
                    return Err("vaultSync.verify");
                }
                Command::Approve(request, fingerprint)
            }
            Self::Recover => {
                let phrase = next()?;
                if phrase.trim().is_empty() {
                    return Err("vaultSync.invalidPhrase");
                }
                Command::Recover(phrase, optional(next()?), passphrase(next()?)?)
            }
            Self::Unlock => Command::Unlock(next()?),
            Self::Change => Command::Change(optional(next()?), passphrase(next()?)?),
        })
    }
}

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
            DialogSpec::new(self.t(title), self.t(hint), self.t(submit)).fields(fields),
            w,
            cx,
            move |s, values, _, cx| match form.command(values) {
                Ok(Command::Recover(phrase, receipt, pass)) if reconnect => {
                    if let Some(expected) = binding.as_ref() {
                        let request = PendingRecovery {
                            mode: expected.mode,
                            phrase: SecretValue::new(phrase),
                            receipt,
                            pass: pass.map(SecretValue::new),
                        };
                        s.run_sync_command(
                            Command::Restart(Box::new(expected.clone()), Some(request)),
                            cx,
                        );
                    }
                }
                Ok(command) => s.run_sync_command(command, cx),
                Err(key) => s.problem(s.t(key), cx),
            },
        );
        self.dialog_options(570., reconnect, true);
    }
}
