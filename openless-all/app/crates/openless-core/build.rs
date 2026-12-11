use std::process::Command;
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
fn source_hash(dir: &std::path::Path, hash: &mut u64) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("core sources")
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            source_hash(&path, hash);
        } else {
            for b in path
                .to_string_lossy()
                .bytes()
                .chain(std::fs::read(&path).expect("core source").into_iter())
            {
                *hash = (*hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
            }
        }
    }
}
fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    for name in ["HEAD", "index"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(path) =
        git(&["symbolic-ref", "-q", "HEAD"]).and_then(|r| git(&["rev-parse", "--git-path", &r]))
    {
        println!("cargo:rerun-if-changed={path}");
    }
    let revision = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_none_or(|s| !s.is_empty());
    // Non-cryptographic reproducibility identity, NOT a signature/security digest.
    let mut source = 0xcbf29ce484222325;
    source_hash(std::path::Path::new("src"), &mut source);
    println!("cargo:rustc-env=OPENLESS_CORE_SOURCE_ID={source:016x}");
    println!("cargo:rustc-env=OPENLESS_CORE_REVISION={revision}");
    println!("cargo:rustc-env=OPENLESS_CORE_DIRTY={dirty}");
}
