//! Linux composition and the shared desktop transport. Only production
//! references count. A test using the same API cannot satisfy these rules.
use std::{collections::HashSet, fs, path::Path};
use syn::{
    visit::{self, Visit},
    Expr, Item, Member,
};

#[derive(Default)]
struct References {
    calls: HashSet<String>,
    paths: HashSet<String>,
    names: HashSet<String>,
    literals: HashSet<String>,
}

impl References {
    fn read(file: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        Self::parse(&text)
    }

    fn parse(text: &str) -> Self {
        let mut refs = Self::default();
        refs.visit_file(&syn::parse_file(text).unwrap());
        refs
    }

    fn require_calls(&self, calls: &[&str]) {
        for name in calls {
            assert!(
                self.calls.contains(*name),
                "missing production call to {name}"
            );
        }
    }

    fn forbid(&self, names: &[&str]) {
        for name in names {
            assert!(
                !self.names.contains(*name),
                "unexpected dependency on {name}"
            );
        }
    }
}

fn qualified(path: &syn::Path) -> String {
    let names = path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>();
    names[names.len().saturating_sub(2)..].join("::")
}

impl<'a> Visit<'a> for References {
    fn visit_macro(&mut self, mac: &'a syn::Macro) {
        if qualified(&mac.path) == "tokio::select" {
            for token in mac.tokens.clone() {
                if let proc_macro2::TokenTree::Group(group) = token {
                    if group.delimiter() == proc_macro2::Delimiter::Brace {
                        if let Ok(block) =
                            syn::parse2::<syn::Block>(proc_macro2::TokenTree::Group(group).into())
                        {
                            self.visit_block(&block);
                        }
                    }
                }
            }
        }
    }
    fn visit_item(&mut self, node: &'a Item) {
        let attrs = match node {
            Item::Fn(f) => &f.attrs,
            Item::Impl(i) => &i.attrs,
            Item::Mod(m) => &m.attrs,
            Item::Use(u) => &u.attrs,
            _ => return visit::visit_item(self, node),
        };
        if !super::rules::test_only(attrs) {
            visit::visit_item(self, node)
        }
    }
    fn visit_impl_item_fn(&mut self, node: &'a syn::ImplItemFn) {
        if !super::rules::test_only(&node.attrs) {
            visit::visit_impl_item_fn(self, node)
        }
    }
    fn visit_expr_call(&mut self, expr: &'a syn::ExprCall) {
        if let Expr::Path(func) = &*expr.func {
            self.calls.insert(qualified(&func.path));
        }
        visit::visit_expr_call(self, expr)
    }
    fn visit_expr_method_call(&mut self, expr: &'a syn::ExprMethodCall) {
        self.calls.insert(expr.method.to_string());
        if let Expr::Field(field) = &*expr.receiver {
            if let Member::Named(name) = &field.member {
                self.calls.insert(format!("{name}.{}", expr.method));
            }
        }
        visit::visit_expr_method_call(self, expr)
    }
    fn visit_field_value(&mut self, f: &'a syn::FieldValue) {
        if matches!(&f.member,Member::Named(name) if name=="qa_runtime") {
            assert!(
                matches!(&f.expr,Expr::Call(c) if matches!(&*c.func,Expr::Path(p) if p.path.is_ident("Some"))),
                "Linux must supply its QA runtime"
            );
            self.calls.insert("qa_runtime".into());
        }
        visit::visit_field_value(self, f)
    }
    fn visit_path(&mut self, p: &'a syn::Path) {
        self.paths.insert(qualified(p));
        visit::visit_path(self, p)
    }
    fn visit_ident(&mut self, id: &'a syn::Ident) {
        self.names.insert(id.to_string());
    }
    fn visit_lit_str(&mut self, lit: &'a syn::LitStr) {
        self.literals.insert(lit.value());
    }
}

#[test]
fn commands_and_events_reach_their_owners() {
    let api = References::read("platforms/linux/host/src/lib.rs");
    api.forbid(&[
        "ActivityStore",
        "CorrectionRuleStore",
        "DictionaryStore",
        "HistoryStore",
        "StylePackStore",
        "HISTORY_CAP",
        "activity",
        "style_pack_store",
        "selection_voice_intent",
        "domains",
    ]);
    let app = References::read("apps/desktop/linux/main.rs");
    app.require_calls(&["openless_ui::run"]);
    for event in ["DesktopEvent::Action", "DesktopEvent::SelectionPressed"] {
        assert!(app.paths.contains(event), "missing host message {event}");
    }
    let ui = References::read("crates/desktop-ui/src/lib.rs");
    for event in [
        "HostAction::ShowQa",
        "HostAction::HideQa",
        "HostAction::ShowSelectionPreview",
        "HostAction::HideSelectionPreview",
        "HostMessage::SelectionEdge",
    ] {
        assert!(ui.paths.contains(event), "missing UI handling for {event}");
    }
    let runtime = References::read("platforms/linux/runtime/src/lib.rs");
    runtime.require_calls(&["host::claim_single_instance", "hotkeys::spawn"]);
    let commands = References::read("platforms/linux/runtime/src/commands.rs");
    commands.require_calls(&[
        "provider_rules::provider_descriptors",
        "list_channels",
        "create_channel",
        "rename_channel",
        "set_channel_provider_type",
        "set_channel_enabled",
        "reorder_channels",
        "set_active_provider",
        "set_credential",
        "delete_channel",
        "provider.validate",
        "provider.list_models",
    ]);
    let builder = References::read("platforms/linux/host/src/backend.rs");
    builder.require_calls(&[
        "qa_runtime",
        "DesktopQaRuntime::new",
        "RemoteInputService::new",
    ]);
    let desktop = References::read("apps/desktop/src/core_adapters.rs");
    desktop.require_calls(&["DesktopQaRuntime::new"]);
    let qa = References::read("crates/adapters-desktop/src/qa.rs");
    qa.require_calls(&["openless_core::answer_qa_with_context"]);
    let rules = [
        "SelectionVoiceDisposition",
        "SelectionVoiceIntent",
        "edit_instruction_mode",
        "resolve_disposition",
    ];
    qa.forbid(&rules);
    let native = References::read("platforms/linux/host/src/qa.rs");
    native.forbid(&rules);
    native.forbid(&["answer_qa_with_context"]);
    native.require_calls(&["transfer_qa_target", "release_target"]);
    let ime = References::read("platforms/linux/host/src/fcitx5.rs");
    assert!(ime.names.contains("prepare_fcitx5"));
    ime.require_calls(&["ensure_plugin_installed", "require_ready"]);
    let selection = References::read("platforms/linux/host/src/selection.rs");
    selection.require_calls(&["revert_target"]);
    for text in selection.literals {
        assert!(
            !text.contains("preview cannot safely retain")
                && !text.contains("replacement cannot be safely reverted")
        );
    }
}

#[test]
fn desktop_sessions_share_the_listener_and_frame_codec() {
    for path in [
        "platforms/linux/host/src/remote_input.rs",
        "apps/desktop/src/remote_server/mod.rs",
        "crates/adapters-desktop/src/remote_server/transport.rs",
        "crates/adapters-desktop/src/remote_server/browser.rs",
    ] {
        let refs = References::read(path);
        refs.forbid(&["RemoteStreamSequence", "next_sequence", "expected_sequence"]);
        if path.ends_with("/transport.rs") {
            refs.require_calls(&["TlsAcceptor::from", "openless_remote_tls::load_or_create"]);
        } else if path.ends_with("/browser.rs") {
            refs.require_calls(&["authenticate"]);
        } else {
            refs.require_calls(&[
                "transport::start",
                "browser::authenticate_ws_hello",
                "RemoteFrameCodec::decode",
            ]);
            refs.forbid(&["TlsAcceptor"]);
            assert!(!refs.calls.contains("TcpListener::bind"));
        }
    }
}

#[test]
fn examples_and_test_setups_do_not_count_as_wiring() {
    let example = References::parse(
        r#"
        /// handler.list_channels() from the docs
        fn show(){log("provider.validate()")}
        #[cfg(test)] mod tests { fn setup(){backend.create_channel();} }
    "#,
    );
    assert!(!example.calls.contains("list_channels"));
    assert!(!example.calls.contains("provider.validate"));
    assert!(!example.calls.contains("create_channel"));
}
