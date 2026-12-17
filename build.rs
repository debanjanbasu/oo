//! Debug-only inspector gate: re-run when the cargo profile changes.
fn main() {
    println!("cargo:rerun-if-env-changed=PROFILE");

    if std::env::var("PROFILE").is_ok_and(|p| p == "dev") {
        println!("cargo:rustc-cfg=inspector_enabled");
        println!("cargo::warning=inspector enabled (dev profile)");
    }
}