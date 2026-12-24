//! Windows shell icon and Details tab metadata for the two shipped executables.
use std::{env, fs, path::PathBuf, process::Command};

fn compiler() -> PathBuf {
    if let Some(path) = env::var_os("WALLENGINE_RC") {
        return path.into();
    }
    env::var_os("ProgramFiles(x86)")
        .and_then(|root| fs::read_dir(PathBuf::from(root).join("Windows Kits/10/bin")).ok())
        .and_then(|dirs| {
            dirs.flatten()
                .map(|d| d.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into())
}

pub fn embed(description: &str) {
    println!("cargo:rerun-if-changed=../platform-win/resources.rs");
    println!("cargo:rerun-if-changed=../platform-win/assets/logo.png");
    println!("cargo:rerun-if-env-changed=WALLENGINE_RC");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // One 128px, 32-bit PNG icon. The ICO directory is 6 + 16 bytes.
    let png = include_bytes!("assets/logo.png");
    assert_eq!(&png[16..24], &[0, 0, 0, 128, 0, 0, 0, 128]);
    let mut ico = vec![0, 0, 1, 0, 1, 0, 128, 128, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png);
    fs::write(out.join("app.ico"), ico).unwrap();

    let name = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");
    let numeric = version.replace('.', ",");
    let rc = format!(
        r#"1 ICON "app.ico"
1 VERSIONINFO
FILEVERSION {numeric},0
PRODUCTVERSION {numeric},0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "ProductName", "WallEngine\0"
   VALUE "FileDescription", "{description}\0"
   VALUE "OriginalFilename", "{name}.exe\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
    );
    fs::write(out.join("app.rc"), rc).unwrap();
    let status = Command::new(compiler())
        .current_dir(&out)
        .args(["/nologo", "/fo", "app.res", "app.rc"])
        .status()
        .expect("Install the Windows SDK or set WALLENGINE_RC to rc.exe");
    assert!(status.success(), "Failed to compile Windows resources");
    println!("cargo:rustc-link-arg={}", out.join("app.res").display());
}
