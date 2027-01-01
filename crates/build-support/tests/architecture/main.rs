//! Workspace rules that need Rust syntax or the identity of a source module.
mod assembly;
mod fixtures;
mod linux;
mod rules;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use syn::visit::Visit;

struct Package {
    name: String,
    dir: PathBuf,
    aliases: Vec<(String, String)>,
}

struct Workspace {
    root: PathBuf,
    packages: Vec<Package>,
}

fn output(command: &mut Command) -> String {
    let result = command.output().expect("run workspace tool");
    assert!(
        result.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).expect("UTF-8 repository paths")
}

impl Workspace {
    fn load() -> Self {
        let cargo = output(Command::new(env!("CARGO")).args([
            "metadata",
            "--offline",
            "--locked",
            "--no-deps",
            "--format-version",
            "1",
        ]));
        let metadata: Value = serde_json::from_str(&cargo).unwrap();
        let root = PathBuf::from(metadata["workspace_root"].as_str().unwrap());
        let packages = metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let manifest = Path::new(p["manifest_path"].as_str().unwrap());
                let dir = manifest
                    .parent()
                    .unwrap()
                    .strip_prefix(&root)
                    .unwrap()
                    .to_owned();
                let aliases = p["dependencies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|dep| {
                        let name = dep["name"].as_str()?.replace('-', "_");
                        Some((dep["rename"].as_str()?.replace('-', "_"), name))
                    })
                    .collect();
                Package {
                    name: p["name"].as_str().unwrap().into(),
                    dir,
                    aliases,
                }
            })
            .collect();
        Self { root, packages }
    }

    fn owner(&self, path: &Path) -> Option<&Package> {
        self.packages
            .iter()
            .filter(|pkg| path.starts_with(&pkg.dir))
            .max_by_key(|pkg| pkg.dir.components().count())
    }

    fn sources(&self) -> BTreeSet<PathBuf> {
        let files = output(Command::new("git").current_dir(&self.root).args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ]));
        files
            .split_terminator('\0')
            .filter(|file| {
                file.ends_with(".rs")
                    && !file.starts_with("vendor/")
                    && !file.starts_with("services/")
            })
            .map(PathBuf::from)
            .filter(|p| self.root.join(p).is_file())
            .collect()
    }

    fn module(&self, file: &Path, target: &str, fixture: bool) -> Result<(), &'static str> {
        let target = target.replace('\\', "/");
        if target.as_bytes().get(1) == Some(&b':') {
            return Err("absolute module path");
        }
        let mut path = file.parent().unwrap().to_path_buf();
        for part in Path::new(&target).components() {
            match part {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                Component::ParentDir if path.pop() => {}
                Component::ParentDir => return Err("module escapes repository"),
                _ => return Err("absolute module path"),
            }
        }
        if path.starts_with("vendor") || path.starts_with("services") {
            return Err("module enters excluded tree");
        }
        let owner = self.owner(file).map(|pkg| &pkg.name);
        let expected = self.owner(&path).map(|pkg| &pkg.name);
        if owner.is_none() || (owner != expected && !fixture) {
            return Err("cross-package module");
        }
        let actual = self
            .root
            .join(&path)
            .canonicalize()
            .map_err(|_| "missing module")?;
        let root = self.root.canonicalize().map_err(|_| "missing workspace")?;
        let dest = actual
            .strip_prefix(root)
            .map_err(|_| "module escapes repository via symlink")?;
        if self.owner(dest).map(|pkg| &pkg.name) != expected {
            return Err("cross-package module via symlink");
        }
        Ok(())
    }
}

#[derive(Default)]
struct Findings {
    errors: Vec<String>,
    modules: Vec<(PathBuf, bool)>,
    paths: usize,
    fixtures: usize,
}

fn inspect(workspace: &Workspace, mut files: BTreeSet<PathBuf>) -> Findings {
    let mut findings = Findings::default();
    let mut visited = HashSet::new();
    findings
        .modules
        .push(("crates/core/src/lib.rs".into(), false));
    // Walk declarations from lib.rs before checking leftover files. A filename
    // such as live_tests.rs gives no permission to bypass production rules.
    while let Some((path, test)) = findings
        .modules
        .pop()
        .or_else(|| files.pop_first().map(|p| (p, false)))
    {
        if !visited.insert((path.clone(), test)) {
            continue;
        }
        files.remove(&path);
        let source = fs::read_to_string(workspace.root.join(&path))
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let syntax = syn::parse_file(&source)
            .unwrap_or_else(|err| panic!("{}:{}: {err}", path.display(), err.span().start().line));
        rules::Scanner::new(workspace, &path, test, &mut findings).visit_file(&syntax);
    }
    findings
}

#[test]
fn product_sources() {
    let workspace = Workspace::load();
    let files = workspace.sources();
    assert!(files.contains(Path::new("crates/core/src/lib.rs")));
    let count = files.len();
    let findings = inspect(&workspace, files);
    println!(
        "{count} Rust sources, {} explicit paths, {} cross-package test fixtures",
        findings.paths, findings.fixtures
    );
    assert!(
        findings.errors.is_empty(),
        "\n{}",
        findings.errors.join("\n")
    );
    assert!(findings.fixtures <= 1, "unexpected cross-package fixtures");
    assert!(
        !workspace.root.join("crates/core/data").exists(),
        "test state leaked into Core"
    );
}
