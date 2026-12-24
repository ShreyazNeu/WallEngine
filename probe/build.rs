fn main() {
    println!("cargo:rerun-if-changed=probe.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}/probe.manifest",
        env!("CARGO_MANIFEST_DIR")
    );
}
