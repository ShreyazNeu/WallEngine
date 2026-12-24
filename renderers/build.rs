use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=shaders");
    println!("cargo:rerun-if-env-changed=FXC");
    let compiler = env::var_os("FXC")
        .map(PathBuf::from)
        .or_else(|| {
            let root = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            fs::read_dir(root)
                .ok()?
                .flatten()
                .map(|d| d.path().join("x64/fxc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "fxc.exe".into());
    for (entry, profile) in [("vertex", "vs_5_0"), ("aurora", "ps_5_0")] {
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(format!("{entry}.cso"));
        let status = Command::new(&compiler)
            .args(["/nologo", "/WX", "/O3", "/T", profile, "/E", entry, "/Fo"])
            .arg(out)
            .arg(
                PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
                    .join("shaders")
                    .join("aurora.hlsl"),
            )
            .status()
            .expect("install Windows SDK or set FXC to fxc.exe");
        assert!(status.success(), "failed to compile {entry}");
    }
}
