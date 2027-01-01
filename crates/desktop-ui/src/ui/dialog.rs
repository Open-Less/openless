use crate::shell::Workspace;
use gpui::{App, Context, Div, SharedString};

pub(crate) type DialogContent = Box<dyn Fn(&Workspace, &Context<Workspace>) -> Div>;
pub(crate) type SubmitGuard = Box<dyn Fn(&Workspace, &App) -> bool>;

pub(crate) struct Field {
    pub(crate) label: SharedString,
    pub(crate) value: String,
    pub(crate) placeholder: Option<SharedString>,
    pub(crate) lines: usize,
    pub(crate) secret: bool,
}
impl Field {
    pub(crate) fn new(label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            placeholder: None,
            lines: 1,
            secret: false,
        }
    }
    pub(crate) fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }
    pub(crate) fn lines(mut self, lines: usize) -> Self {
        self.lines = lines;
        self
    }
    pub(crate) fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
}

pub(crate) struct DialogSpec {
    pub(crate) title: SharedString,
    pub(crate) message: SharedString,
    pub(crate) accept: SharedString,
    pub(crate) fields: Vec<Field>,
    pub(crate) width: Option<f32>,
    pub(crate) danger: bool,
    pub(crate) submit_when: Option<SubmitGuard>,
    pub(crate) extra: Option<DialogContent>,
}
impl DialogSpec {
    pub(crate) fn new(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        accept: impl Into<SharedString>,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            accept: accept.into(),
            fields: Vec::new(),
            width: None,
            danger: false,
            submit_when: None,
            extra: None,
        }
    }
    pub(crate) fn fields(mut self, fields: Vec<Field>) -> Self {
        self.fields = fields;
        self
    }

    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn destructive(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub(crate) fn submit_when(
        mut self,
        check: impl Fn(&Workspace, &App) -> bool + 'static,
    ) -> Self {
        self.submit_when = Some(Box::new(check));
        self
    }

    pub(crate) fn content(
        mut self,
        render: impl Fn(&Workspace, &Context<Workspace>) -> Div + 'static,
    ) -> Self {
        self.extra = Some(Box::new(render));
        self
    }
}
