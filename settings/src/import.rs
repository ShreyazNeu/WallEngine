use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use wallengine_core::{
    config::encode,
    layout::Rect,
    project::{Entry, Project, asset, bounded},
    video::Renderer,
};
use wallengine_renderers::{Source, Video, shader};
use windows::{
    Win32::{Foundation::*, Graphics::Direct3D::Fxc::*, UI::WindowsAndMessaging::*},
    core::{PCSTR, s, w},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub fn root(check: bool) -> Result<PathBuf> {
    let mut root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Missing profile")?)
        .join("WallEngine");
    if check {
        root.push("manager-check")
    }
    Ok(root.join("library"))
}
fn expand(
    root: &Path,
    file: &Path,
    depth: u8,
    remaining: &mut u32,
    out: &mut String,
) -> Result<()> {
    if depth > 12 || *remaining == 0 {
        return Err("Nested or circular #include".into());
    }
    *remaining -= 1;
    let source = String::from_utf8(bounded(file, 1024 * 1024)?)?;
    for line in source.lines() {
        if let Some(include) = line.trim().strip_prefix("#include") {
            let name = include
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or("Expected a quoted include")?;
            if name.contains(':') || Path::new(name).has_root() {
                return Err("Expected a relative include".into());
            }
            let rel = file
                .parent()
                .ok_or("Missing include folder")?
                .strip_prefix(root)?
                .join(name);
            expand(
                root,
                &asset(root, rel.to_str().ok_or("Invalid include")?)?,
                depth + 1,
                remaining,
                out,
            )?;
        } else {
            out.push_str(line);
            out.push('\n');
        }
        if out.len() > 1024 * 1024 {
            return Err("Expanded HLSL too large".into());
        }
    }
    Ok(())
}
const FLAGS: u32 = D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_WARNINGS_ARE_ERRORS;
fn compile(source: &str) -> Result<Vec<u8>> {
    let (mut code, mut errors) = (None, None);
    // SAFETY: source and output slots live through compilation. No native include
    // handler can open files. Copy blob bytes before releasing the COM objects.
    unsafe {
        let status = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("ps_5_0"),
            FLAGS,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(e) = status {
            if let Some(msg) = errors {
                let bytes =
                    std::slice::from_raw_parts(msg.GetBufferPointer().cast(), msg.GetBufferSize());
                return Err(String::from_utf8_lossy(bytes)
                    .trim_end_matches('\0')
                    .to_owned()
                    .into());
            }
            return Err(e.into());
        }
        let blob = code.ok_or("No pixel shader")?;
        Ok(
            std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())
                .to_vec(),
        )
    }
}
const W: u32 = 960;
const H: u32 = 540;
struct Surface(HWND);
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: this import thread owns the hidden window until all rendering has stopped.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
fn capture(project: &Project, dir: &Path, software: bool) -> Result<()> {
    // SAFETY: the built-in STATIC class requires no user data or subclass.
    let window = Surface(unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Preview"),
            WS_POPUP,
            0,
            0,
            W as i32,
            H as i32,
            None,
            None,
            None,
            None,
        )?
    });
    let parent = window.0.0 as isize;
    let poster = dir.join("preview.png");
    if !project.video {
        let pixels = shader::preview(shader::Source {
            parent,
            bounds: Rect {
                x: 0,
                y: 0,
                width: W as i32,
                height: H as i32,
            },
            scale: 1.,
            cache: Some((dir.into(), project.textures.len())),
        })
        .map_err(|e| e.to_string())?;
        image::save_buffer(poster, &pixels, W, H, image::ColorType::Rgba8)?;
        return Ok(());
    }
    let source = Source {
        parent,
        adapter: None,
        path: project.source.clone(),
        poster: Some(poster),
        fit: project.display.fit,
        fps: project.display.fps,
        scale: 1.,
        allow_software: software,
    };
    let job = thread::spawn(move || {
        let result = (|| -> std::result::Result<(), wallengine_renderers::Failure> {
            let mut player = Video::init(source)?;
            let end = Instant::now() + Duration::from_secs(15);
            while !player.frame()? {
                if Instant::now() >= end {
                    return Err("Video preview timed out".into());
                }
                thread::park_timeout(end.saturating_duration_since(Instant::now()));
            }
            player.destroy();
            Ok(())
        })();
        // SAFETY: the owner keeps the window live while pumping mpv child messages.
        unsafe {
            let _ = PostMessageW(Some(HWND(parent as _)), WM_APP, WPARAM(0), LPARAM(0));
        }
        result
    });
    // SAFETY: this thread owns the temporary message queue and window.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == window.0 && msg.message == WM_APP {
                break;
            }
            DispatchMessageW(&msg);
        }
    }
    job.join()
        .map_err(|_| "Preview worker failed")?
        .map_err(|e| e.to_string())?;
    Ok(())
}
fn decode(path: &Path) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?)
}
fn hash_file(hash: &mut Sha256, path: &Path) -> Result<()> {
    let mut file = fs::File::open(path)?;
    hash.update(file.metadata()?.len().to_le_bytes());
    let mut input = std::io::BufReader::new(&mut file);
    use std::io::BufRead;
    loop {
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        hash.update(bytes);
        let n = bytes.len();
        input.consume(n);
    }
    Ok(())
}
pub fn prepare(path: &Path, root: &Path, software: bool) -> Result<String> {
    let absolute = std::path::absolute(path)?;
    let path = absolute.as_path();
    let project = Project::open(path)?;
    let mut hash = Sha256::new();
    hash.update(b"wallengine-v1/main/ps_5_0/inputs32/rgba8");
    hash.update(FLAGS.to_le_bytes());
    hash.update(project.source.to_string_lossy().as_bytes());
    hash_file(&mut hash, path)?;
    let mut source = String::new();
    if project.video {
        let meta = fs::metadata(&project.source)?;
        hash.update(meta.len().to_le_bytes());
        hash.update(
            meta.modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_le_bytes(),
        );
    } else {
        expand(
            path.parent().ok_or("Missing project folder")?,
            &project.source,
            0,
            &mut 128,
            &mut source,
        )?;
        hash.update(source.as_bytes());
        hash_file(
            &mut hash,
            &PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing Windows path")?)
                .join("System32/d3dcompiler_47.dll"),
        )?;
    }
    for asset in project.textures.iter().chain(&project.preview) {
        hash_file(&mut hash, asset)?;
    }
    fs::create_dir_all(root)?;
    let mut key = String::with_capacity(64);
    for b in hash.finalize() {
        use std::fmt::Write;
        write!(key, "{b:02x}")?;
    }
    let dest = root.join(&key);
    if let Ok(entry) = Entry::read(&dest)
        && entry.ready(&dest)
        && dest.join("thumb.png").is_file()
    {
        return Ok(key);
    }
    let staging = root.join(format!(
        ".import-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&staging)?;
    let result = (|| -> Result<()> {
        if !project.video {
            fs::write(staging.join("main.cso"), compile(&source)?)?;
            for (i, path) in project.textures.iter().enumerate() {
                let img = decode(path)?;
                if img.width() > 4096 || img.height() > 4096 {
                    return Err("Max texture dimension is 4096".into());
                }
                let mut file = fs::File::create(staging.join(format!("{i}.rgba")))?;
                file.write_all(&img.width().to_le_bytes())?;
                file.write_all(&img.height().to_le_bytes())?;
                file.write_all(img.to_rgba8().as_raw())?;
            }
        }
        capture(&project, &staging, software)?;
        let preview = staging.join("preview.png");
        let picture = decode(project.preview.as_ref().unwrap_or(&preview))?;
        if project.preview.is_some() {
            picture.save(&preview)?;
        }
        picture
            .thumbnail(320, 180)
            .save(staging.join("thumb.png"))?;
        fs::write(
            staging.join("origin.txt"),
            path.to_string_lossy().as_bytes(),
        )?;
        let entry = Entry {
            title: project.title,
            video: project.video.then_some(project.source),
            textures: project.textures.len(),
            display: project.display,
        };
        fs::write(staging.join("entry.json"), encode(&entry)?)?;
        if dest.exists() {
            // Repair only absent files of this exact revision. Preserve live previews.
            for file in fs::read_dir(&staging)? {
                let file = file?;
                let to = dest.join(file.file_name());
                if !to.exists() {
                    fs::rename(file.path(), to)?;
                }
            }
        } else {
            fs::rename(&staging, &dest)?;
        }
        Ok(())
    })();
    // Only remove a private temporary directory successfully created by this call.
    if staging.exists() {
        let _ = fs::remove_dir_all(staging);
    }
    result?;
    Ok(key)
}
