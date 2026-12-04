use std::fs;
use std::path::Path;

use tempfile::TempDir;

use files_cleaner_core::{
    move_old_settings, read_config, read_section, recent_scan_roots, record_recent_scan_root,
    save_config, save_section, SettingChange,
};

#[test]
fn the_old_settings_files_move_into_one_and_are_deleted() {
    let dir = TempDir::new().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write("config.json", r#"{"neverTouch":[],"notifications":true}"#);
    write(
        "recent-scan-roots.json",
        r#"[{"path":"/Users/me/Downloads","lastScanned":1}]"#,
    );
    write(
        "onboarding.json",
        r#"{"introductionSeen":true,"multiSelectSeen":false}"#,
    );
    write("reading-pace.json", r#"{"secondsPerFile":3.5}"#);
    write("grouping-models-offer.json", r#"{"answer":"download"}"#);
    let settings = dir.path().join("settings.json");

    move_old_settings(&settings).unwrap();

    let home = Path::new("/Users/me");
    assert_eq!(
        read_config(&settings, home).unwrap().notifications,
        Some(true)
    );
    assert_eq!(
        read_section::<serde_json::Value>(&settings, "readingPace").unwrap()["secondsPerFile"],
        3.5
    );
    assert_eq!(
        read_section::<serde_json::Value>(&settings, "onboarding").unwrap()["introductionSeen"],
        true
    );
    assert_eq!(recent_scan_roots(&settings).len(), 1);
    let mut left: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["settings.json"]);
}

#[test]
fn saving_one_section_keeps_the_others() {
    let dir = TempDir::new().unwrap();
    let settings = dir.path().join("settings.json");
    let home = Path::new("/Users/me");
    save_section(
        &settings,
        "readingPace",
        serde_json::json!({ "secondsPerFile": 2 }),
    )
    .unwrap();
    record_recent_scan_root(&settings, dir.path()).unwrap();

    save_config(&settings, &SettingChange::Notifications(false), home).unwrap();

    assert_eq!(
        read_config(&settings, home).unwrap().notifications,
        Some(false)
    );
    assert_eq!(
        read_section::<serde_json::Value>(&settings, "readingPace").unwrap()["secondsPerFile"],
        2
    );
    assert_eq!(recent_scan_roots(&settings).len(), 1);
}
