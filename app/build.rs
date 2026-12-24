#[path = "../platform-win/resources.rs"]
mod resources;

fn main() {
    resources::embed("WallEngine.Host", "WallEngine Background Host");
    println!("cargo:rerun-if-changed=../probe/probe.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}/../probe/probe.manifest",
        env!("CARGO_MANIFEST_DIR")
    );
}
