use anyhow::Result;
use std::path::PathBuf;
use tokio::fs;

#[tokio::main]
async fn main() -> Result<()> {
    println!("cargo:rerun-if-changed=src/schemas");
    let schema_dir = PathBuf::from("src/schemas");
    if !schema_dir.exists() {
        return Ok(());
    }

    let mut schemas = Vec::new();
    let mut entries = fs::read_dir(&schema_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path.extension() == Some("capnp".as_ref()) {
            schemas.push(path);
        }
    }

    if !schemas.is_empty() {
        let mut cmd = recapnc::CapnpCommand::new();
        cmd.src_prefix("src/schemas");
        for s in &schemas {
            cmd.file(s);
        }
        cmd.write_to_out_dir();
    }

    Ok(())
}
