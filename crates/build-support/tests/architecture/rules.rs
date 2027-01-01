use super::{Findings, Workspace};
use proc_macro2::{Span, TokenStream, TokenTree};
use std::path::{Path, PathBuf};
use syn::{
    ext::IdentExt,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{self, Visit},
    Attribute, Expr, Item, Lit, Meta, Stmt, Token, UseTree,
};

pub(super) fn test_only(attrs: &[Attribute]) -> bool {
    fn requires_test(meta: &Meta) -> bool {
        if meta.path().is_ident("test") {
            return true;
        }
        let Meta::List(list) = meta else { return false };
        let Ok(conditions) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return false;
        };
        (list.path.is_ident("all") && conditions.iter().any(requires_test))
            || (list.path.is_ident("any")
                && !conditions.is_empty()
                && conditions.iter().all(requires_test))
    }
    attrs.iter().any(|a| {
        a.path().is_ident("cfg") && a.parse_args::<Meta>().is_ok_and(|m| requires_test(&m))
    })
}

fn imports(tree: &UseTree, base: &str, bindings: &mut Vec<(String, String)>) {
    let path = |id: &syn::Ident| {
        if id == "self" {
            base.trim_end_matches("::").to_owned()
        } else {
            format!("{base}{}", id.unraw())
        }
    };
    match tree {
        UseTree::Path(p) => imports(&p.tree, &format!("{}::", path(&p.ident)), bindings),
        UseTree::Group(g) => g
            .items
            .iter()
            .for_each(|item| imports(item, base, bindings)),
        UseTree::Name(n) => {
            let value = path(&n.ident);
            bindings.push((value.rsplit("::").next().unwrap().into(), value));
        }
        UseTree::Rename(r) => bindings.push((r.rename.unraw().to_string(), path(&r.ident))),
        UseTree::Glob(_) => bindings.push(("*".into(), format!("{base}*"))),
    }
}

pub(super) fn bindings(item: &Item, names: &mut Vec<(String, String)>) {
    match item {
        Item::Use(u) => imports(&u.tree, "", names),
        Item::ExternCrate(e) => {
            if let Some((_, id)) = &e.rename {
                names.push((id.unraw().to_string(), e.ident.unraw().to_string()));
            }
        }
        _ => {}
    }
}

pub(super) fn path_name(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|p| p.ident.unraw().to_string())
        .collect::<Vec<_>>()
        .join("::")
}

pub(super) fn resolve(aliases: &[(String, String)], mut path: String) -> String {
    for _ in 0..aliases.len() {
        let first = path.split("::").next().unwrap();
        let Some((_, target)) = aliases.iter().rev().find(|(key, _)| key == first) else {
            break;
        };
        if target.split("::").next() == Some(first) {
            break;
        }
        path.replace_range(..first.len(), target);
    }
    path
}

fn is_include(aliases: &[(String, String)], name: String) -> bool {
    matches!(
        resolve(aliases, name).as_str(),
        "include" | "std::include" | "core::include"
    )
}

fn string(expr: &Expr) -> Option<String> {
    if let Expr::Lit(expr) = expr {
        if let Lit::Str(s) = &expr.lit {
            return Some(s.value());
        }
    }
    None
}

fn generated(mac: &syn::Macro) -> bool {
    let Ok(Expr::Macro(concat)) = mac.parse_body::<Expr>() else {
        return false;
    };
    let Ok(args) = concat
        .mac
        .parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
    else {
        return false;
    };
    let Some(Expr::Macro(env)) = args.first() else {
        return false;
    };
    concat.mac.path.is_ident("concat")
        && args.len() == 2
        && env.mac.path.is_ident("env")
        && env
            .mac
            .parse_body::<syn::LitStr>()
            .is_ok_and(|name| name.value() == "OUT_DIR")
        && string(&args[1])
            .is_some_and(|s| s.starts_with('/') && !s.contains("..") && !s.contains('\\'))
}

fn raw_operation(name: &str) -> bool {
    matches!(
        name,
        "list_history"
            | "list_activity"
            | "list_activity_apps"
            | "usage_recorder"
            | "data_dir"
            | "home_dir"
            | "locate_recording"
            | "export_recording"
            | "locate_history_material"
            | "resolve_history_materials"
            | "delete_history_reference_image"
            | "read_credential"
            | "set_credential"
            | "remove_credential"
            | "set_active_provider"
            | "create_channel"
            | "invalidate_channel_test"
            | "set_channel_provider_type"
            | "vocabulary_groups"
            | "write_vocabulary_group"
            | "append_vocabulary_phrases"
            | "update_settings"
            | "sync_set_ui_preferences_checked"
            | "sync_now"
            | "sync_disconnect"
            | "sync_configure_custom_webdav"
            | "sync_configure_official"
    )
}

pub(super) struct Scanner<'a> {
    workspace: &'a Workspace,
    findings: &'a mut Findings,
    file: &'a Path,
    path: String,
    module_dir: PathBuf,
    aliases: Vec<(String, String)>,
    test: bool,
    core: bool,
    inner: bool,
    view: bool,
    native: bool,
    permissions: bool,
    linux_entry: bool,
    host: bool,
}

impl<'a> Scanner<'a> {
    pub(super) fn new(
        workspace: &'a Workspace,
        file: &'a Path,
        test: bool,
        findings: &'a mut Findings,
    ) -> Self {
        let path = file.to_str().unwrap().replace('\\', "/");
        let pkg = workspace.owner(file);
        let root = pkg.map(|pkg| pkg.name.as_str()).unwrap_or("");
        let src = path.contains("/src/");
        let mut module_dir = file.parent().unwrap().to_path_buf();
        if !matches!(
            file.file_name().unwrap().to_str(),
            Some("mod.rs" | "lib.rs" | "main.rs")
        ) {
            module_dir.push(file.file_stem().unwrap());
        }
        Self {
            workspace,
            findings,
            file,
            module_dir,
            test,
            aliases: pkg.map(|pkg| pkg.aliases.clone()).unwrap_or_default(),
            core: src && root == "openless-core",
            inner: src
                && matches!(
                    root,
                    "openless-domain" | "openless-application" | "openless-sync-protocol"
                ),
            view: src
                && matches!(root, "openless-ui" | "openless-desktop-ui")
                && !matches!(
                    path.as_str(),
                    "crates/desktop-ui/src/bench.rs" | "crates/desktop-ui/src/overlay_selftest.rs"
                ),
            native: matches!(
                path.as_str(),
                "crates/desktop-ui/src/access/platform.rs"
                    | "crates/desktop-ui/src/window_manager/macos.rs"
                    | "crates/desktop-ui/src/window_manager/linux.rs"
                    | "crates/desktop-ui/src/window_manager/windows.rs"
                    | "crates/desktop-ui/src/window_manager/windows/hit_test.rs"
            ),
            linux_entry: path == "apps/desktop/linux/main.rs"
                || path.starts_with("platforms/linux/runtime/src/"),
            permissions: path.ends_with("/permissions.rs") || path.contains("/permissions/"),
            host: [
                "apps/desktop/src/",
                "platforms/android/rust/src/",
                "platforms/harmony/rust/src/",
                "platforms/ios-host/src/",
                "platforms/linux/host/src/",
            ]
            .iter()
            .any(|prefix| path.starts_with(prefix)),
            path,
        }
    }

    fn reject(&mut self, span: Span, reason: &str) {
        self.findings
            .errors
            .push(format!("{}:{}: {reason}", self.path, span.start().line));
    }

    fn native_call(&mut self, span: Span) {
        if self.view && !self.native {
            self.reject(span, "move native calls to a platform adapter");
        }
    }

    fn enter<'b>(&mut self, items: impl Iterator<Item = &'b Item>) -> usize {
        let offset = self.aliases.len();
        let mut spans = Vec::new();
        for item in items {
            let start = self.aliases.len();
            bindings(item, &mut self.aliases);
            for _ in start..self.aliases.len() {
                spans.push(item.span());
            }
        }
        for (i, span) in spans.into_iter().enumerate() {
            self.check_path(self.aliases[offset + i].1.clone(), span);
        }
        offset
    }

    fn member(&mut self, name: &str, span: Span) {
        if self.view && raw_operation(name) {
            self.reject(
                span,
                &format!("call a complete Core business operation instead of {name}"),
            );
        }
        if self.permissions
            && matches!(
                name,
                "probe_input_stream" | "build_input_stream" | "build_input_stream_raw" | "tccutil"
            )
        {
            self.reject(
                span,
                "permission checks must not start audio or reset choices",
            );
        }
    }

    fn check_path(&mut self, path: String, span: Span) {
        let path = resolve(&self.aliases, path);
        let parts: Vec<_> = path.split("::").collect();
        let segments = parts.as_slice();
        if self.linux_entry
            && !self.test
            && parts.iter().any(|name| {
                matches!(
                    *name,
                    "ASR_PRESETS"
                        | "LLM_PRESETS"
                        | "OMNI_PRESETS"
                        | "serve_dir"
                        | "OPENLESS_QT_NATIVE_TOKEN"
                )
            })
        {
            self.reject(span, "use Core provider settings and typed Linux events");
        }

        if self.inner
            && matches!(
                segments,
                ["std", "fs" | "env" | "process" | "*", ..]
                    | ["std", "os", "unix", "net", ..]
                    | [
                        "std",
                        "net",
                        "TcpStream" | "TcpListener" | "UdpSocket" | "ToSocketAddrs" | "*",
                        ..
                    ]
            )
        {
            self.reject(span, &format!("use a host port for {path}"));
        }
        if self.view {
            match segments {
                ["std" | "tokio" | "async_std", "fs" | "net" | "process" | "*", ..]
                | ["fs_ops" | "tempfile", ..] => {
                    self.reject(span, "use an application file or host port")
                }
                ["openless_core", "net", ..] => {
                    self.reject(span, "network requests belong in Core")
                }
                _ => {}
            }
        }
        if self.core {
            match segments {
                ["std", "os", _, "net", ..] | ["std", "fs", ..] if !self.test => {
                    self.reject(span, "use the host port");
                }
                ["tokio", "runtime", "Runtime", "new"] => self.reject(span, "private runtime"),
                ["tokio", "runtime", "Builder", "new_current_thread" | "new_multi_thread"]
                    if !self.test =>
                {
                    self.reject(span, "private runtime")
                }
                ["tokio", "runtime", "Handle", "current" | "try_current"]
                    if self.path != "crates/core/src/config.rs" =>
                {
                    self.reject(span, "runtime handle lookup outside TaskSpawner")
                }
                ["tokio", "spawn"] | ["tokio", "task", "spawn" | "spawn_local"] if !self.test => {
                    self.reject(span, "use the injected TaskSpawner")
                }
                _ => {}
            }
        }
        if self.host
            && matches!(
                segments,
                [
                    ..,
                    "PreferencesStore",
                    "open"
                        | "open_with_profile"
                        | "open_with_profile_defaults"
                        | "fallback"
                        | "fallback_with_profile"
                ]
            )
        {
            self.reject(span, "use the data-directory preferences scope");
        }
        if self.path.starts_with("apps/desktop/") && segments.first() == Some(&"openless_ui") {
            if segments.contains(&"onboarding_complete") {
                self.reject(span, "read onboarding through Core");
            }
            let leaf = self.path.trim_start_matches("apps/desktop/src/");
            if leaf.starts_with("persistence/")
                || leaf.starts_with("core_adapters/")
                || matches!(leaf, "core_adapters.rs" | "updates.rs" | "diagnostics.rs")
            {
                self.reject(span, "host service imports UI");
            }
        }
        if parts.len() > 1 || self.permissions {
            self.member(parts.last().unwrap(), span);
        }
    }

    fn desktop_dispatch(&self, item: &syn::ItemMod, cfg: Option<&Meta>, path: &str) -> bool {
        if !self.path.starts_with("apps/desktop/src/") {
            return false;
        }
        let platform = match cfg {
            Some(Meta::Path(name)) if name.is_ident("windows") => "windows",
            Some(Meta::NameValue(os))
                if os.path.is_ident("target_os")
                    && string(&os.value).as_deref() == Some("macos") =>
            {
                "macos"
            }
            _ => return false,
        };
        let name = self.file.file_stem().unwrap().to_string_lossy();
        let feature = if name == "main" {
            item.ident.unraw().to_string()
        } else {
            name.into_owned()
        };
        path == format!("{feature}/{platform}.rs") || path == format!("{feature}/{platform}/mod.rs")
    }

    fn module_path(&mut self, item: &syn::ItemMod, meta: &Meta, cfg: Option<&Meta>) {
        if let Meta::List(list) = meta {
            if list.path.is_ident("cfg_attr") {
                match list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) {
                    Ok(args) => {
                        for arg in args.iter().skip(1) {
                            self.module_path(item, arg, args.first());
                        }
                    }
                    Err(_) => self.reject(list.span(), "invalid conditional module attributes"),
                }
            }
        }
        if !meta.path().is_ident("path") {
            return;
        }
        self.findings.paths += 1;
        let Meta::NameValue(value) = meta else {
            return self.reject(meta.span(), "invalid module path");
        };
        let Some(target) = string(&value.value) else {
            return self.reject(meta.span(), "non-literal module path");
        };
        let fixture = self.path == "crates/core/src/lib.rs"
            && item.ident == "host_profiles"
            && test_only(&item.attrs)
            && target == "../../../platforms/shared/src/lib.rs";
        if self.core && !fixture {
            self.reject(meta.span(), "use the owning module in Core");
        } else if let Err(msg) = self.workspace.module(self.file, &target, fixture) {
            self.reject(meta.span(), &format!("{msg}: {target}"));
        } else if fixture {
            self.findings.fixtures += 1;
        } else if !self.desktop_dispatch(item, cfg, &target) {
            self.reject(
                meta.span(),
                "use ordinary modules except for desktop platform dispatch",
            );
        }
    }

    // A macro body is a token tree. Check paths in nested groups without
    // treating strings, quoted examples or comments as executable Rust.
    fn tokens(&mut self, stream: TokenStream) {
        let mut tokens = stream.into_iter().peekable();
        let mut dot = false;
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Group(group) => self.tokens(group.stream()),
                TokenTree::Ident(id) => {
                    if id == "unsafe" {
                        self.native_call(id.span());
                    }
                    let mut path = id.unraw().to_string();
                    if dot {
                        self.member(&path, id.span());
                    }
                    while matches!(tokens.peek(),Some(TokenTree::Punct(p)) if p.as_char()==':') {
                        tokens.next();
                        if !matches!(tokens.peek(),Some(TokenTree::Punct(p)) if p.as_char()==':') {
                            break;
                        }
                        tokens.next();
                        let Some(TokenTree::Ident(_)) = tokens.peek() else {
                            break;
                        };
                        path.push_str("::");
                        path.push_str(&tokens.next().unwrap().to_string());
                    }
                    if matches!(tokens.peek(),Some(TokenTree::Punct(p)) if p.as_char()=='!')
                        && is_include(&self.aliases, path.clone())
                    {
                        self.reject(id.span(), "nested include! outside OUT_DIR");
                    }
                    self.check_path(path, id.span());
                }
                TokenTree::Punct(p) if p.as_char() == '.' => {
                    dot = true;
                    continue;
                }
                _ => {}
            }
            dot = false;
        }
    }
}

impl<'ast> Visit<'ast> for Scanner<'_> {
    fn visit_file(&mut self, ast: &'ast syn::File) {
        let offset = self.enter(ast.items.iter());
        visit::visit_file(self, ast);
        self.aliases.truncate(offset);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let offset = self.enter(block.stmts.iter().filter_map(|s| match s {
            Stmt::Item(i) => Some(i),
            _ => None,
        }));
        visit::visit_block(self, block);
        self.aliases.truncate(offset);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        for attr in &item.attrs {
            self.module_path(item, &attr.meta, None);
        }
        let previous = self.test;
        self.test |= test_only(&item.attrs);
        let name = item.ident.unraw().to_string();
        if let Some((_, items)) = &item.content {
            self.module_dir.push(&name);
            let offset = self.enter(items.iter());
            for child in items {
                self.visit_item(child);
            }
            self.aliases.truncate(offset);
            self.module_dir.pop();
        } else if self.core {
            let dir = self.module_dir.join(&name);
            for path in [dir.with_extension("rs"), dir.join("mod.rs")] {
                if self.workspace.root.join(&path).is_file() {
                    self.findings.modules.push((path, self.test));
                }
            }
        }
        self.test = previous;
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        let previous = self.test;
        self.test |= test_only(&f.attrs);
        visit::visit_item_fn(self, f);
        self.test = previous;
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let previous = self.test;
        self.test |= test_only(&f.attrs);
        if self.core
            && matches!(
                f.sig.ident.to_string().as_str(),
                "set_preferences"
                    | "set_preferences_validated"
                    | "set_preferences_preserving_style"
                    | "set_preferences_preserving_style_validated"
            )
            && (!self.test || matches!(f.vis, syn::Visibility::Public(_)))
        {
            self.reject(
                f.sig.span(),
                "legacy settings writers must be private test fixtures",
            );
        }
        visit::visit_impl_item_fn(self, f);
        self.test = previous;
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.check_path(path_name(path), path.span());
        visit::visit_path(self, path);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.member(&call.method.unraw().to_string(), call.method.span());
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        if let syn::Member::Named(id) = &field.member {
            self.member(&id.unraw().to_string(), id.span());
        }
        visit::visit_expr_field(self, field);
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        if matches!(
            self.path.as_str(),
            "crates/core/src/api.rs" | "crates/core/src/events.rs" | "crates/core/src/types.rs"
        ) || self.path.starts_with("crates/core/src/api/")
        {
            if let (syn::Visibility::Public(_), Some(id)) = (&field.vis, &field.ident) {
                let name = id.unraw().to_string().to_lowercase();
                if !matches!(name.as_str(), "rendered_token" | "approval_token")
                    && [
                        "secret",
                        "token",
                        "api_key",
                        "password",
                        "authorization",
                        "pin",
                    ]
                    .iter()
                    .any(|word| name.contains(word))
                {
                    self.reject(
                        id.span(),
                        "review secret-like public field on the API surface",
                    );
                }
            }
        }
        visit::visit_field(self, field);
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        if self.path.starts_with("crates/core/")
            && matches!(&field.member,syn::Member::Named(id) if id=="data_dir")
        {
            let mut value = &field.expr;
            while let Expr::MethodCall(call) = value {
                value = &call.receiver;
            }
            if string(value).as_deref() == Some("data") {
                self.reject(field.span(), "shared data directory");
            }
        }
        visit::visit_field_value(self, field);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if self.view {
            if let Expr::Path(func) = &*call.func {
                let mut ids = func.path.segments.iter().rev().map(|s| s.ident.to_string());
                let (method, owner) = (ids.next(), ids.next());
                if (method.as_deref() == Some("action")
                    && owner.as_deref() == Some("MenuItem")
                    && call.args.first().and_then(string).as_deref() == Some("Refresh"))
                    || (method.as_deref() == Some("new")
                        && owner.as_deref() == Some("KeyBinding")
                        && matches!(call.args.get(1),Some(Expr::Path(p)) if p.path.is_ident("Refresh")))
                {
                    self.reject(call.span(), "manual refresh belongs to lifecycle events");
                }
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        if self.linux_entry && !self.test {
            let text = lit.value();
            if (text.starts_with("https://") && text.contains("/v1"))
                || ["/api/events", "/api/invoke", "OPENLESS_QT_NATIVE_TOKEN"]
                    .iter()
                    .any(|part| text.contains(part))
            {
                self.reject(
                    lit.span(),
                    "retired Linux transport or embedded provider endpoint",
                );
            }
        }
        if self.view {
            if let Some((owner, "refresh" | "syncNow")) = lit.value().rsplit_once('.') {
                let name = owner.to_lowercase();
                if name.contains("sync") || name == "webdav" {
                    self.reject(lit.span(), "manual refresh belongs to lifecycle events");
                }
            }
        }
        if self.permissions && lit.value() == "tccutil" {
            self.reject(lit.span(), "permission checks must not reset choices");
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if is_include(&self.aliases, path_name(&mac.path)) {
            if self.core {
                self.reject(mac.span(), "use the owning module in Core");
            } else if !generated(mac) {
                self.reject(mac.span(), "include! outside OUT_DIR");
            }
        } else {
            self.tokens(mac.tokens.clone());
        }
    }

    fn visit_expr_unsafe(&mut self, block: &'ast syn::ExprUnsafe) {
        self.native_call(block.span());
        visit::visit_expr_unsafe(self, block);
    }
    fn visit_abi(&mut self, abi: &'ast syn::Abi) {
        self.native_call(abi.span());
    }
    fn visit_signature(&mut self, sig: &'ast syn::Signature) {
        if sig.unsafety.is_some() {
            self.native_call(sig.span());
        }
        visit::visit_signature(self, sig);
    }
    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.unsafety.is_some() {
            self.native_call(item.span());
        }
        let previous = self.test;
        self.test |= test_only(&item.attrs);
        visit::visit_item_impl(self, item);
        self.test = previous;
    }
    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        if item.unsafety.is_some() {
            self.native_call(item.span());
        }
        visit::visit_item_trait(self, item);
    }
}
