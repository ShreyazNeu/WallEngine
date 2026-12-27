//! One reusable poster for the last local video. The cache is never applied
//! directly: Windows recovery owns a separate, immutable per-session copy.
use std::{fs, path::Path, time::UNIX_EPOCH};

fn key(video: &Path) -> Option<String> {
    let meta = video.metadata().ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!(
        "{}:{}:{}",
        modified.as_nanos(),
        meta.len(),
        video.to_str()?
    ))
}

pub fn cached(root: &Path, video: &Path) -> Option<std::path::PathBuf> {
    let stored = fs::read_to_string(root.join("last-video.key")).ok()?;
    (stored == key(video)?).then(|| root.join("last-video.jpg"))
}

pub fn remember(root: &Path, video: &Path, poster: &Path) -> std::io::Result<()> {
    let Some(key) = key(video) else { return Ok(()) };
    let index = root.join("last-video.key");
    // Invalidate before replacing the image. Interrupted writes become cache misses.
    fs::write(&index, "")?;
    fs::copy(poster, root.join("last-video.jpg"))?;
    fs::write(index, key)
}

#[test]
fn changed_or_missing_media_cannot_reuse_old_poster() {
    let root = std::env::temp_dir().join(format!("wallengine-cache-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let video = root.join("sample.mp4");
    fs::write(&video, b"sample").unwrap();
    assert!(cached(&root, &video).is_none());
    remember(&root, &video, &video).unwrap();
    assert!(cached(&root, &video).is_some());
    fs::write(&video, b"different").unwrap();
    assert!(cached(&root, &video).is_none());
    fs::remove_file(&video).unwrap();
    assert!(cached(&root, &video).is_none());
    fs::remove_file(root.join("last-video.key")).unwrap();
    fs::remove_file(root.join("last-video.jpg")).unwrap();
    fs::remove_dir(root).unwrap();
}
