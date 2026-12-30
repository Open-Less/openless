//! A call in a test, a worker branch or an unrelated function cannot initialize a host.
use super::rules::{bindings, path_name, resolve};
use std::path::Path;
use syn::{
    visit::{self, Visit},
    Block, Expr, ImplItem, Item, Stmt,
};

fn initializer(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Try(e) => initializer(&e.expr),
        Expr::MethodCall(e) => initializer(&e.receiver),
        Expr::Call(e) if e.attrs.is_empty() => {
            let Expr::Path(path) = &*e.func else {
                return None;
            };
            Some(path_name(&path.path))
        }
        _ => None,
    }
}

#[derive(Default)]
struct OpensStorage {
    names: Vec<(String, String)>,
    opened: bool,
}
impl<'ast> Visit<'ast> for OpensStorage {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(func) = &*call.func {
            let path = resolve(&self.names, path_name(&func.path));
            let mut parts = path.rsplit("::");
            let (method, owner) = (parts.next(), parts.next());
            self.opened |= matches!(
                (owner, method),
                (Some("UsageLedger"), Some("at_data_dir"))
                    | (
                        Some("BackendRepositories"),
                        Some("open" | "open_persistent")
                    )
                    | (
                        Some("OpenLessBackend"),
                        Some("new" | "new_with_repositories")
                    )
                    | (Some("persistence"), Some("data_dir"))
                    | (Some("gate"), Some("open_for_data_dir"))
            );
        }
        visit::visit_expr_call(self, call);
    }
}

fn installed(block: &Block, required: &str, scope: &[Item]) -> bool {
    let mut access = OpensStorage::default();
    for item in scope {
        bindings(item, &mut access.names);
    }
    for stmt in &block.stmts {
        if let Stmt::Item(item) = stmt {
            bindings(item, &mut access.names);
        }
    }
    let required = resolve(&access.names, required.to_owned());
    for statement in &block.stmts {
        if let Stmt::Expr(expr, _) = statement {
            if initializer(expr)
                .map(|name| resolve(&access.names, name))
                .is_some_and(|call| call == required || call.ends_with(&format!("::{required}")))
            {
                return true;
            }
        }
        access.visit_stmt(statement);
        if access.opened {
            return false;
        }
    }
    false
}

#[test]
fn host_ports_precede_repository_access() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (file, function, ports) in [
        ("apps/desktop/src/main.rs", "main", "filesystem::install"),
        (
            "apps/desktop/src/main.rs",
            "connect",
            "platform_policy::install",
        ),
        (
            "platforms/android/rust/src/host_graph.rs",
            "construct",
            "filesystem::install platform_policy::install",
        ),
        (
            "platforms/ios-host/src/lib.rs",
            "create_with_credentials",
            "host_filesystem::install platform_policy::install",
        ),
        (
            "platforms/harmony/rust/src/lib.rs",
            "build_host",
            "filesystem::install platform_policy::install",
        ),
        (
            "platforms/linux/host/src/backend.rs",
            "install_host_ports",
            "filesystem::install platform_policy::install",
        ),
        (
            "platforms/linux/host/src/backend.rs",
            "from_shared_providers_with_usage_listener",
            "install_host_ports",
        ),
        (
            "platforms/linux/host/src/backend.rs",
            "build",
            "install_host_ports",
        ),
    ] {
        let ast = syn::parse_file(&std::fs::read_to_string(root.join(file)).unwrap()).unwrap();
        let body = ast
            .items
            .iter()
            .find_map(|item| match item {
                Item::Fn(f) if f.sig.ident == function => Some(f.block.as_ref()),
                Item::Impl(block) => block.items.iter().find_map(|i| match i {
                    ImplItem::Fn(f) if f.sig.ident == function => Some(&f.block),
                    _ => None,
                }),
                _ => None,
            })
            .unwrap_or_else(|| panic!("review moved host entry {file}::{function}"));
        for port in ports.split_whitespace() {
            assert!(
                installed(body, port, &ast.items),
                "{file}::{function} must call {port} before opening storage"
            );
        }
    }
}

#[test]
fn initialization_in_a_branch_or_after_the_first_open_is_insufficient() {
    for code in [
        "{ if worker { filesystem::install(); } }",
        "{ let db = BackendRepositories::open(&dir)?; filesystem::install(); }",
        "{ let _ = UsageLedger::at_data_dir(dir); filesystem::install(); }",
        "{ use openless_core::BackendRepositories as Repos; Repos::open_persistent(dir, profile)?; filesystem::install(); }",
        "{ local_store::gate::open_for_data_dir(&root)?; filesystem::install(); }",
        r#"{ let _ = "filesystem::install()"; }"#,
    ] {
        assert!(!installed(
            &syn::parse_str(code).unwrap(),
            "filesystem::install", &[]
        ));
    }
}

#[test]
fn host_order_uses_file_imports_and_the_first_actual_open() {
    let imports = syn::parse_file("use openless_core::BackendRepositories as Stores;").unwrap();
    for (body, valid) in [
        (
            "{ filesystem::install(); Stores::open_persistent(dir, profile)?; }",
            true,
        ),
        (
            "{ Stores::open_persistent(dir, profile)?; filesystem::install(); }",
            false,
        ),
    ] {
        assert_eq!(
            installed(
                &syn::parse_str(body).unwrap(),
                "filesystem::install",
                &imports.items
            ),
            valid
        );
    }
}
