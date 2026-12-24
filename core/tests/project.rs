use std::fs;
use wallengine_core::project::Project;

#[test]
fn import_only_local_supported_projects() {
    let dir = std::env::temp_dir().join(format!("we-project-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("project.json");
    fs::write(dir.join("a.hlsl"), "float4 main():SV_Target{return 1;}").unwrap();
    let valid = r#"{"version":1,"type":"shader","title":"Sky","source":"a.hlsl","fpsCap":24}"#;
    fs::write(&path, valid).unwrap();
    assert_eq!(Project::open(&path).unwrap().display.fps, 24);
    for bad in [
        "{".into(),
        valid.replace(":1", ":2"),
        valid.replace(":24", ":0"),
        valid.replace("shader", "web"),
        valid.replace("a.hlsl", "missing.hlsl"),
        valid.replace("a.hlsl", "../a.hlsl"),
        valid.replace("a.hlsl", "https://test/a.hlsl"),
        valid.replace("24}", r#"24,"passes":[]}"#),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(Project::open(&path).is_err());
    }
    fs::remove_file(path).unwrap();
    fs::remove_file(dir.join("a.hlsl")).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn assignments_survive_reload_and_cannot_escape_library() {
    use wallengine_core::config::{Config, encode};
    let mut c = Config {
        project: Some("a".repeat(64)),
        ..Default::default()
    };
    c.projects.insert("right".into(), "b".repeat(64));
    let restored = Config::parse(&encode(&c).unwrap()).unwrap();
    assert_eq!(restored.selection("right"), Some("b".repeat(64).as_str()));
    assert_eq!(restored.selection("left"), c.project.as_deref());
    c.projects.insert("right".into(), "../cache".into());
    assert!(c.validate().is_err());
}
