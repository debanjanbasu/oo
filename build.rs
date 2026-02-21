use std::path::Path;
use tokio::{fs, task::spawn_blocking};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=src/schemas");

    if Path::new("src/schemas").exists() {
        let mut entries = fs::read_dir("src/schemas").await?;
        let mut schemas = Vec::new();

        while let Some(e) = entries.next_entry().await? {
            if e.path().extension() == Some("capnp".as_ref()) {
                schemas.push(e.path());
            }
        }

        if !schemas.is_empty() {
            spawn_blocking(move || {
                let mut cmd = recapnc::CapnpCommand::new();
                cmd.src_prefix("src/schemas");
                for s in &schemas {
                    cmd.file(s);
                }
                cmd.write_to_out_dir();
            })
            .await?;
        }
    }

    Ok(())
}
