use super::*;

const UI: &str = "crates/desktop-ui/src/shell.rs";
const CORE: &str = "crates/core/src/api/history.rs";

fn check(file: &str, code: &str, expected: Option<&str>) {
    let mut findings = Findings::default();
    let syntax = syn::parse_file(&format!("fn check() {{ {code}\n }}")).expect(code);
    let repo = Workspace {
        root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        packages: [
            "crates/core",
            "crates/domain",
            "crates/application",
            "crates/sync-protocol",
            "apps/desktop",
            "crates/desktop-ui",
            "crates/adapters-desktop",
            "platforms/macos",
            "platforms/windows",
            "platforms/shared",
            "platforms/ios-host",
            "platforms/android/rust",
            "platforms/harmony/rust",
            "platforms/linux/host",
        ]
        .iter()
        .map(|dir| Package {
            name: format!("openless-{}", dir.rsplit('/').next().unwrap()),
            dir: dir.into(),
            aliases: vec![("backend".into(), "openless_core".into())],
        })
        .collect(),
    };
    rules::Scanner::new(&repo, file.as_ref(), false, &mut findings).visit_file(&syntax);
    let errors = findings.errors.join("\n");
    match expected {
        None => assert!(errors.is_empty(), "{file}: {code}\n{errors}"),
        Some(msg) => assert!(
            errors.contains(msg),
            "expected {msg} in {file}: {code}\n{errors}"
        ),
    }
}

#[test]
fn infrastructure_is_rejected_even_with_aliases_but_literals_and_addresses_are_allowed() {
    for layer in ["domain", "application", "sync-protocol"] {
        let file = format!("crates/{layer}/src/feature.rs");
        for legal in [
            "use std::net::IpAddr; // std::fs::read(p)",
            "use std::net; let _ = net::Ipv4Addr::LOCALHOST.to_string();",
            "use std::net as io; let _ = io::Ipv6Addr::LOCALHOST;",
            "use std::{net::{IpAddr as Host, Ipv4Addr}, path::Path};",
            r##"let doc = r#"std::fs::read() // fn x() {}"#;"##,
            "/* outer /* inner */ std::process::exit(2) */",
            "use std as runtime; let _ = runtime::net::IpAddr::V4(v);",
        ] {
            check(&file, legal, None);
        }
        for bad in [
            "std::fs::read(path)",
            "use std::{collections::HashMap, fs};",
            "use ::std::net::{IpAddr, TcpStream};",
            "use std::net::*;",
            "use std::env::var;",
            "use std::net as io; io::TcpStream::connect(addr)",
            "use std::os::unix::net::UnixListener;",
            "std :: fs :: read(path)",
            "use std as runtime; runtime::fs::read(path)",
            "extern crate std as os; os::process::Command::new(cmd)",
            "use a as b; use std as a; b::fs::read(path)",
            "use std::{self as os}; os::r#fs::read(path)",
            "let _ = some_macro!(std :: fs :: read(path));",
        ] {
            check(&file, bad, Some("host port"));
        }
    }
}

#[test]
fn ui_uses_business_operations_and_platform_adapters() {
    for illegal in [
        "core.list_activity()",
        "core.list_activity_apps(year)",
        "core.services().usage_recorder",
        "core.read_credential(key)",
        "core.set_credential(key,value)",
        "core.invalidate_channel_test(kind,id)",
        "core.update_settings(prefs,options,runtime)",
        "core.sync_now().await",
        "core.list_history()",
        "OpenLessBackend::write_vocabulary_group(&core,previous,group)",
        "core.data_dir()",
        "self.desktop.core\n.config().data_dir",
        "core.config().home_dir",
        "openless_core::recording_retention::locate_recording(root,id)",
        "core.delete_history_reference_image(&id,sequence)",
        "core\n.sync_set_ui_preferences_checked(locale,scale,revision)",
        "use openless_core::OpenLessBackend as Service; Service::read_credential(&c,k)",
        "use backend::recording_retention::export_recording as export; export(dir,id)",
    ] {
        check(UI, illegal, Some("business operation"));
        check(CORE, illegal, None);
    }
    for legal in [
        "core.history_snapshot()?",
        "core.history_material_for_preview(&id, &reference)?",
        "core.recording_for_playback(&id)?",
        "core.export_start_directory()",
        "crate::motion::config().speed",
        "core.usage_report(period)?",
        "core.commit_interface(boot,revision).await",
        "// core.set_credential(key,value)\ncore.save_provider_edit(edit).await",
        r#"label("core.update_settings(settings)")"#,
    ] {
        check(UI, legal, None);
    }
    for bad in [
        "openless_core::net::http()",
        "use openless_core::{net as client,SessionId};",
        "use openless_core as svc; svc::net::http()",
        "backend::net::http()",
    ] {
        check(UI, bad, Some("network"));
    }
    for key in ["sync.refresh", "cloudSync.syncNow", "webDav.refresh"] {
        check(UI, &format!("label({key:?})"), Some("manual refresh"));
    }
    for bad in [
        "use std::{fs, io};",
        "use tokio as rt; rt::fs::read(path).await",
        "use tempfile::TempDir;",
    ] {
        check(UI, bad, Some("file or host port"));
    }
    for bad in [
        "unsafe impl Send for Foo {}",
        "unsafe { foo() }",
        "extern \"C\" { fn f(); }",
    ] {
        check(UI, bad, Some("platform adapter"));
    }
    check(
        "crates/desktop-ui/src/window_manager/windows/extra.rs",
        "unsafe fn f() {}",
        Some("platform adapter"),
    );
    check(
        "crates/desktop-ui/src/window_manager/macos.rs",
        "unsafe extern \"C\" { fn f(); }",
        None,
    );
}

#[test]
fn native_services_are_independent_of_the_renderer() {
    for name in [
        "persistence/credentials.rs",
        "core_adapters.rs",
        "core_adapters/capture.rs",
        "diagnostics.rs",
        "updates.rs",
    ] {
        let path = format!("apps/desktop/src/{name}");
        check(&path, "openless_ui::startup::times()", Some("host service"));
        check(
            &path,
            "use openless_ui as ui; ui::startup::times()",
            Some("host service"),
        );
        check(&path, "openless_core::startup::times()", None);
    }
    check(
        "apps/desktop/src/shortcuts.rs",
        "openless_ui::onboarding_complete(root)",
        Some("onboarding"),
    );
    let permissions = "platforms/macos/src/permissions.rs";
    check(permissions, "// never invoke tccutil\n", None);
    for bad in [
        r#"Command::new("tccutil")"#,
        "api.probe_input_stream()",
        "device.build_input_stream::<f32>()",
    ] {
        check(permissions, bad, Some("permission"));
    }
    for root in [
        "apps/desktop/src/main.rs",
        "platforms/android/rust/src/host_graph.rs",
        "platforms/harmony/rust/src/lib.rs",
        "platforms/ios-host/src/lib.rs",
        "platforms/linux/host/src/backend.rs",
    ] {
        check(
            root,
            "PreferencesStore::at_data_dir_with_profile(dir, profile)",
            None,
        );
        for ctor in [
            "open",
            "open_with_profile_defaults",
            "open_with_profile",
            "fallback",
            "fallback_with_profile",
        ] {
            check(
                root,
                &format!(
                    "use openless_core::PreferencesStore as Store; Store::{ctor}(path,profile)"
                ),
                Some("preferences scope"),
            );
        }
    }
}

#[test]
fn only_the_declared_test_fixture_may_cross_packages() {
    let entry = "crates/core/src/lib.rs";
    let path = r#"#[path = "../../../platforms/shared/src/lib.rs"] mod host_profiles;"#;
    check(entry, &format!("#[cfg(test)] {path}"), None);
    check(
        entry,
        &format!("/* #[cfg(test)] */ {path}"),
        Some("owning module"),
    );
    check(
        entry,
        &format!("#[cfg(test)] {path} {path}"),
        Some("owning module"),
    );
    for bad in [
        r#"#[path = "../storage.rs"] mod storage;"#,
        r#"#[cfg_attr(test, path = "../storage.rs")] mod storage;"#,
        r##"#[path = r#"../storage.rs"#] mod storage;"##,
        r#"include!("other_tests.rs");"#,
        r#"#[cfg_attr(unix, allow(unused),cfg_attr(test,path="other.rs"))] mod storage;"#,
    ] {
        check(CORE, bad, Some("owning module"));
    }
    for code in [
        r#"std::include!("../../../platforms/shared/src/lib.rs");"#,
        r#"::core::include!("other.rs");"#,
        r#"use std::include as load; load!("other.rs");"#,
        r#"outer!(std::include!("other.rs"));"#,
    ] {
        check(
            "crates/domain/src/lib.rs",
            code,
            Some("include! outside OUT_DIR"),
        );
    }
    check(
        UI,
        r#"include!(concat!(env!("OUT_DIR"), "/messages.rs"));"#,
        None,
    );
    check(
        UI,
        r#"include!(concat!(env!("OUT_DIR"), "/../../escape.rs"));"#,
        Some("OUT_DIR"),
    );
    check(
        UI,
        r#"include!(concat!(env!("OUT_DIR"), "/x.rs", "/../other.rs"));"#,
        Some("OUT_DIR"),
    );
    let app = "apps/desktop/src/main.rs";
    check(
        app,
        r#"#[cfg_attr(windows,path="selection/windows.rs")] mod selection;"#,
        None,
    );
    check(
        app,
        r#"#[cfg_attr(target_os = "macos", path = "asr/macos/mod.rs")] mod asr;"#,
        None,
    );
    for path in [
        r#"#[path = "selection/windows.rs"] mod selection;"#,
        r#"#[cfg_attr(windows, path = "selection/macos.rs")] mod selection;"#,
        r#"#[cfg_attr(windows, path = "selection/windows.rs")] mod hotkey;"#,
    ] {
        check(app, path, Some("platform dispatch"));
    }
    check(
        "platforms/android/rust/src/asr.rs",
        r#"#[path = "asr/models.rs"] mod models;"#,
        Some("platform dispatch"),
    );
    check(
        app,
        r#"#[path = "../../../../outside.rs"] mod x;"#,
        Some("escapes repository"),
    );
    check(
        app,
        r#"#[path = "../../../vendor/cpal/src/lib.rs"] mod x;"#,
        Some("excluded tree"),
    );
    check(
        "platforms/windows/host/tests/old.rs",
        r#"#[path = "../src/host_document/old.rs"] mod old;"#,
        Some("missing module"),
    );
    for path in [
        "macos/host/src/ok.rs",
        "windows/host/src/core_adapters.rs",
        "shared/src/lib.rs",
        "shared/live_settings.rs",
        "windows/host/src/a.rs",
        "linux/host/src/ok.rs",
    ] {
        for src in [app, UI, "crates/adapters-desktop/src/lib.rs"] {
            check(
                src,
                &format!(
                    r##"#[cfg_attr(windows, path = r#"../../../platforms/{path}"#)] mod leaked;"##
                ),
                Some("cross-package"),
            );
        }
    }
}

#[test]
fn only_test_modules_can_bypass_the_task_spawner() {
    check(
        CORE,
        "#[cfg(test)] mod tests { fn f(){tokio::spawn(async {});} }",
        None,
    );
    for source in [
        "tokio::spawn(async {})",
        "use tokio::spawn as launch; launch(async {})",
        "#[cfg(test)] mod helpers {} fn f() { tokio::spawn(async {}); }",
        "#[cfg(any(test,windows))] fn f() {tokio::task::spawn(async {});}",
    ] {
        check(CORE, source, Some("TaskSpawner"));
    }
    for source in [
        "tokio::runtime::Runtime::new()",
        "tokio::runtime::Builder::new_current_thread().build()",
        "use tokio::runtime::Builder as Builder; Builder::new_multi_thread().build()",
    ] {
        check(CORE, source, Some("private runtime"));
    }
    check(
        CORE,
        "#[cfg(test)] fn test() { tokio::runtime::Builder::new_current_thread().build(); }",
        None,
    );
    check(
        CORE,
        "std::os::unix::net::UnixStream::connect(path)",
        Some("host port"),
    );
    check(
        CORE,
        "use tokio::runtime::Handle; Handle::current()",
        Some("runtime handle"),
    );
    check(
        CORE,
        "let settings = Config { data_dir: \"data\".into() };",
        Some("shared data"),
    );
    check(
        CORE,
        "struct Cred { pub api_key: String }",
        Some("public field"),
    );
    check(
        CORE,
        "struct Status { pub approval_token: String, pub rendered_token: String }",
        None,
    );
}

#[test]
fn test_exemption_follows_declared_modules_and_stops_at_their_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Workspace {
        root: temp.path().into(),
        packages: vec![Package {
            name: "openless-core".into(),
            dir: "crates/core".into(),
            aliases: vec![],
        }],
    };
    let spawn = "fn launch(){tokio::spawn(async{});}";
    let mut files = BTreeSet::new();
    for (name, contents) in [
        ("lib.rs", "mod engine; mod service;"),
        (
            "engine.rs",
            "#[cfg(test)] mod tests { mod startup; } mod startup;",
        ),
        ("engine/tests/startup.rs", spawn),
        ("engine/startup.rs", ""),
        ("service/mod.rs", "#[cfg(test)] mod tests;"),
        ("service/tests.rs", "mod nested;"),
        ("service/tests/nested.rs", spawn),
    ] {
        let path = Path::new("crates/core/src").join(name);
        fs::create_dir_all(repo.root.join(path.parent().unwrap())).unwrap();
        fs::write(repo.root.join(&path), contents).unwrap();
        files.insert(path);
    }
    let legal = inspect(&repo, files.clone());
    assert!(legal.errors.is_empty(), "{:?}", legal.errors);
    for (name, prefix) in [
        ("engine/startup.rs", ""),
        ("service/mod.rs", "#[cfg(test)] mod tests;"),
        ("live_tests.rs", ""),
        ("after.rs", "#[cfg(test)] mod helpers {}"),
    ] {
        let path = Path::new("crates/core/src").join(name);
        fs::write(repo.root.join(&path), format!("{prefix}\n{spawn}")).unwrap();
        files.insert(path);
    }
    let illegal = inspect(&repo, files);
    assert_eq!(illegal.errors.len(), 4, "{:?}", illegal.errors);
    for name in [
        "engine/startup.rs",
        "service/mod.rs",
        "live_tests.rs",
        "after.rs",
    ] {
        assert!(illegal
            .errors
            .iter()
            .any(|e| e.contains(&format!("src/{name}:2:")) && e.contains("TaskSpawner")));
    }
}

#[test]
fn module_targets_cannot_leave_their_owner_through_a_link() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Workspace {
        root: temp.path().join("repo"),
        packages: vec![Package {
            name: "app".into(),
            dir: "app".into(),
            aliases: vec![],
        }],
    };
    fs::create_dir_all(repo.root.join("app")).unwrap();
    let file = Path::new("app/lib.rs");
    assert_eq!(
        repo.module(file, "/etc/file.rs", false),
        Err("absolute module path")
    );
    assert_eq!(
        repo.module(file, r"C:\project\file.rs", false),
        Err("absolute module path")
    );
    #[cfg(unix)]
    {
        fs::write(temp.path().join("code.rs"), "").unwrap();
        std::os::unix::fs::symlink(temp.path().join("code.rs"), repo.root.join("app/other.rs"))
            .unwrap();
        assert_eq!(
            repo.module(file, "other.rs", false),
            Err("module escapes repository via symlink")
        );
    }
}

#[test]
fn production_writers_and_linux_presets_cannot_return_in_disguise() {
    let code = "impl Client { pub fn set_preferences(&self) {} }";
    check(CORE, code, Some("legacy settings"));
    check(
        CORE,
        "impl Client { #[cfg(test)] pub(crate) fn set_preferences(&self){} }",
        None,
    );
    check(
        CORE,
        "impl Client { #[cfg(test)] pub fn set_preferences(&self){} }",
        Some("legacy settings"),
    );
    let shell = "platforms/linux/runtime/src/commands.rs";
    check(
        shell,
        "let preset = constants::ASR_PRESETS;",
        Some("Core provider settings"),
    );
    check(
        shell,
        r#"client("https://service.example/v1")"#,
        Some("embedded provider"),
    );
    check(shell, r#"transport("/api/invoke")"#, Some("retired Linux"));
    check(shell, "// serve_dir() is gone\ncall()", None);
}

#[test]
fn filesystem_policy_distinguishes_path_methods_from_ports() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("example.rs");
    let compile = |code: &str| {
        fs::write(&source, code).unwrap();
        Command::new("clippy-driver")
            .env(
                "CLIPPY_CONF_DIR",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/architecture"),
            )
            .args([
                "--crate-type=lib",
                "--edition=2021",
                "--emit=metadata",
                "--error-format=json",
                "-Fclippy::disallowed_methods",
                "--out-dir",
            ])
            .arg(dir.path())
            .arg(&source)
            .output()
            .expect("install the workspace Clippy component")
    };
    let legal = compile(
        r#"
        use std::path::Path;
        pub trait Storage { fn exists(&self, path: &Path) -> bool; }
        pub fn stored(fs: &dyn Storage, dir: &Path) -> bool { fs.exists(&dir.join("data")) }
    "#,
    );
    assert!(
        legal.status.success(),
        "{}",
        String::from_utf8_lossy(&legal.stderr)
    );
    let illegal = compile(
        r#"
        use std::path::{Path as Location, PathBuf};
        pub fn inspect(dir: &Location, file: PathBuf) {
            let _ = dir.read_dir();
            let _ = file.exists();
            let _ = Location::canonicalize(dir);
        }
    "#,
    );
    let diagnostics = String::from_utf8(illegal.stderr).unwrap();
    let errors = diagnostics
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["code"]["code"] == "clippy::disallowed_methods")
        .count();
    assert!(!illegal.status.success() && errors == 3, "{diagnostics}");
}
