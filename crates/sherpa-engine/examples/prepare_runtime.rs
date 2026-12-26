use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("usage: prepare_runtime <data-dir>"))?,
    );
    anyhow::ensure!(
        !root.as_os_str().is_empty() && args.next().is_none(),
        "usage: prepare_runtime <data-dir>"
    );
    let root = if root.is_absolute() {
        root
    } else {
        std::env::current_dir()?.join(root)
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(openless_sherpa_engine::ensure_installed(root.clone(), true))?;
    println!(
        "{}",
        openless_sherpa_engine::Library(root).install_dir().display()
    );
    Ok(())
}
