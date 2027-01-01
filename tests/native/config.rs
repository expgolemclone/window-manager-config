use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use window_manager_config::config::{read, schema_version};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn configuration() -> Value {
    read(&root().join("windows")).unwrap()
}

#[test]
fn configuration_preserves_console_office_outlook_and_libreoffice_rules() {
    let config = configuration();
    let rule = |kind: &str, id: &str, strategy: &str| json!({"kind": kind, "id": id, "matching_strategy": strategy});
    assert_eq!(
        config["manage_rules"],
        json!([
            rule("Class", "ConsoleWindowClass", "Equals"),
            [
                rule("Exe", "airi.exe", "Equals"),
                rule("Title", "AIRI", "Equals")
            ]
        ])
    );
    assert!(config["ignore_rules"].as_array().unwrap().contains(&rule(
        "Exe",
        "OUTLOOK.EXE",
        "Equals"
    )));
    assert!(
        config["ignore_rules"]
            .as_array()
            .unwrap()
            .contains(&rule("Class", "_WwB", "Legacy"))
    );
    assert_eq!(
        config["layered_applications"],
        json!([
            rule("Exe", "EXCEL.EXE", "Equals"),
            rule("Exe", "POWERPNT.EXE", "Equals"),
            rule("Exe", "WINWORD.EXE", "Equals")
        ])
    );
    assert!(
        config["object_name_change_applications"]
            .as_array()
            .unwrap()
            .contains(&rule("Exe", "soffice.bin", "Equals"))
    );
}

#[test]
fn only_the_local_profile_overrides_window_settings() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    fs::write(
        file("komorebi.json"),
        r#"{"border_width":4,"mouse_follows_focus":false}"#,
    )
    .unwrap();
    fs::write(file("glass.json"), r#"{"border_width":2}"#).unwrap();
    let plain = read(dir.path()).unwrap();
    fs::rename(file("glass.json"), file("glass.local.json")).unwrap();
    let selected = read(dir.path()).unwrap();
    assert_ne!(plain["border_width"], selected["border_width"]);
    assert_eq!(
        selected["mouse_follows_focus"],
        plain["mouse_follows_focus"]
    );
    fs::write(file("glass.local.json"), "[]").unwrap();
    assert!(read(dir.path()).is_err());
}

#[test]
fn schema_version_rejects_missing_malformed_and_foreign_urls() {
    for schema in [
        json!(null),
        json!("https://example.com/v1.2.3/schema.json"),
        json!("https://raw.githubusercontent.com/LGUG2Z/komorebi/v1..3/schema.json"),
    ] {
        assert!(schema_version(&json!({"$schema": schema})).is_err());
    }
}

#[test]
fn configuration_directory_is_explicit_absolute_and_complete() {
    assert!(window_manager_config::config::directory(Path::new(".")).is_err());
    let temporary = tempfile::tempdir().unwrap();
    let directory = temporary.path().join("日本語's configuration");
    fs::create_dir(&directory).unwrap();
    assert!(window_manager_config::config::directory(&directory).is_err());
    fs::write(directory.join("komorebi.json"), "{}\n").unwrap();
    assert!(window_manager_config::config::directory(&directory).is_err());
    fs::write(directory.join("whkdrc"), ".shell cmd\n").unwrap();
    assert_eq!(
        window_manager_config::config::directory(&directory).unwrap(),
        directory.canonicalize().unwrap()
    );
    assert!(window_manager_config::config::directory(&directory.join("komorebi.json")).is_err());
}

fn check_text(path: &Path) {
    let bytes = fs::read(path).unwrap();
    assert!(
        std::str::from_utf8(&bytes).is_ok(),
        "{} is not UTF-8",
        path.display()
    );
    assert!(
        !bytes.windows(2).any(|pair| pair == b"\r\n"),
        "{} has CRLF",
        path.display()
    );
}

fn check_directory(path: &Path) {
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            check_directory(&path);
        } else {
            check_text(&path);
        }
    }
}

#[test]
fn maintained_native_sources_and_configuration_are_utf8_lf() {
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "README.md",
        ".gitignore",
        ".gitattributes",
        "windows/komorebi.json",
        "windows/whkdrc",
        "windows/appearance.json",
        "windows/start-pins.json",
        "windows/glass.json",
        "windows/apply.rs",
    ] {
        check_text(&root().join(name));
    }
    check_directory(&root().join("windows/windhawk"));
    check_directory(&root().join("src"));
    check_directory(&root().join("tests/native"));
}
