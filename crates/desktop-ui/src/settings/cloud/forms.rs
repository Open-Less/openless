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
            Self::Recover => Command::Recover(next()?, optional(next()?), passphrase(next()?)?),
            Self::Unlock => Command::Unlock(next()?),
            Self::Change => Command::Change(optional(next()?), passphrase(next()?)?),
        })
    }
}

impl Workspace {
    pub(super) fn sync_form(&mut self, form: Form, w: &mut Window, cx: &mut Context<Self>) {
        let field = |key: &str| Field::new(self.t(key), "");
        let pass = || field("vaultSync.passphrase").secret();
        let (title, hint, submit, fields) = match form {
            Form::Custom => (
                "vaultSync.custom",
                "vaultSync.intro",
                "vaultSync.test",
                vec![
                    field("vaultSync.url").placeholder("https://"),
                    field("vaultSync.username"),
                    field("vaultSync.password").secret(),
                ],
            ),
            Form::Create => (
                "vaultSync.create",
                "vaultSync.saveHint",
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
                "vaultSync.verify",
                "vaultSync.enroll",
                vec![field("vaultSync.receipt").lines(3), pass()],
            ),
            Form::Recover => (
                "vaultSync.recover",
                "vaultSync.noAnchor",
                "vaultSync.recover",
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
                Ok(command) => s.run_sync_command(command, cx),
                Err(key) => s.problem(s.t(key), cx),
            },
        );
        self.dialog_options(570., false, true);
    }
}
