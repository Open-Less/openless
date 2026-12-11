//! Regenerate public provider metadata for the browser UI preview.

use openless_core::{domains::ProviderKind, provider_rules::provider_descriptors};
use std::{fs, path::Path};

fn main() -> anyhow::Result<()> {
    let destination = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src/lib/ipc/mock-provider-descriptors.json");
    let providers = [ProviderKind::Llm, ProviderKind::Asr, ProviderKind::Omni]
        .into_iter()
        .flat_map(provider_descriptors)
        .collect::<Vec<_>>();
    let mut bytes = serde_json::to_vec_pretty(&providers)?;
    bytes.push(b'\n');
    fs::write(&destination, bytes)?;
    println!(
        "Provider preview catalog exported to {}",
        destination.display()
    );
    Ok(())
}
