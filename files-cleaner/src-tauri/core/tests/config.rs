mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::scan_root;
use files_cleaner_core::{
    load_config, read_config, reset_config, save_config, ConfigError, DateField, DateGrouping,
    DefaultCopyRule, GroupBy, NameHow, NameMatch, Rule, RuleMatch, SettingChange, EXAMPLE_CONFIG,
};

fn error(text: &str) -> ConfigError {
    load_config(text, Path::new("/Users/me")).unwrap_err()
}

#[test]
fn the_example_config_loads_with_no_never_touch_paths() {
    let config = load_config(EXAMPLE_CONFIG, Path::new("/Users/me")).unwrap();

    assert!(config.never_touch.is_empty());
    assert!(!EXAMPLE_CONFIG.contains("\"rules\"") && !EXAMPLE_CONFIG.contains("\"duplicates\""));
}

#[test]
fn settings_default_to_nothing_set() {
    let config = load_config("{}", Path::new("/Users/me")).unwrap();

    assert!(config.never_touch.is_empty());
}

#[test]
fn the_old_trash_destination_setting_is_ignored() {
    for value in ["holdingFolder", "systemTrash", "bin"] {
        let text = format!(r#"{{ "trashDestination": "{value}" }}"#);
        load_config(&text, Path::new("/Users/me")).unwrap();
    }
}

#[test]
fn the_old_duplicate_handling_setting_is_ignored() {
    for value in [
        r#""trash""#,
        r#""followRules""#,
        r#""leave""#,
        r#""delete""#,
        "3",
    ] {
        let text = format!(r#"{{ "duplicates": {value}, "neverTouch": ["~/Keep"] }}"#);
        let config = load_config(&text, Path::new("/Users/me")).unwrap();
        assert_eq!(
            config.never_touch,
            [PathBuf::from("/Users/me/Keep")],
            "{value}"
        );
    }
}

#[test]
fn invalid_json_reports_line_and_column() {
    let err = error("{\n  \"neverTouch\": []\n  \"notifications\": true\n}");

    assert_eq!((err.line, err.column), (Some(3), Some(3)));
    assert!(
        !err.message.contains("line"),
        "position is not repeated in the message: {}",
        err.message
    );
}

#[test]
fn unknown_setting_values_are_rejected_with_their_line() {
    let err = error("{\n  \"defaultCopyRule\": \"bin\"\n}");
    assert_eq!(err.line, Some(2));
    assert!(err.message.contains("bin"), "{}", err.message);
}

#[test]
fn misspelled_keys_are_rejected() {
    let err = error(r#"{ "grouping": { "folderTreshold": 0.5 } }"#);

    assert!(err.message.contains("folderTreshold"), "{}", err.message);
}

#[test]
fn never_touch_paths_must_be_absolute_or_in_home() {
    let err = error(r#"{ "neverTouch": ["Downloads/Keep"] }"#);

    assert!(err.message.contains("Downloads/Keep"), "{}", err.message);
}

#[test]
fn a_saved_config_with_old_rules_loads_and_saves() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let rules = r#"[{ "name": "Installers", "match": { "extensions": ["dmg"] }, "then": { "trash": true } }]"#;
    fs::write(
        &path,
        format!(r#"{{ "config": {{ "neverTouch": ["~/Keep"], "rules": {rules} }} }}"#),
    )
    .unwrap();
    let home = Path::new("/Users/me");

    save_config(&path, &SettingChange::FolderThreshold(Some(0.73)), home).unwrap();

    let text = fs::read_to_string(&path).unwrap();
    let config = read_config(&path, home).unwrap();
    assert_eq!(config.grouping.folder_threshold, 0.73);
    assert_eq!(config.never_touch, [PathBuf::from("/Users/me/Keep")]);
    assert!(text.contains("\"~/Keep\""), "{text}");
}

#[test]
fn an_out_of_range_grouping_value_is_rejected_with_its_line() {
    let err = error("{\n  \"grouping\": {\n    \"smallestFolder\": 1\n  }\n}");

    assert_eq!((err.line, err.column), (Some(3), Some(5)));
    assert!(err.message.contains("2 and 10"), "{}", err.message);
}

#[test]
fn refusing_notifications_is_saved_in_the_config() {
    let root = scan_root();
    let path = root.path().join("settings.json");
    let home = Path::new("/Users/me");
    assert_eq!(
        load_config(EXAMPLE_CONFIG, home).unwrap().notifications,
        None
    );

    save_config(&path, &SettingChange::Notifications(false), home).unwrap();

    let config = read_config(&path, home).unwrap();
    assert_eq!(config.notifications, Some(false));
}

#[test]
fn the_default_copy_rule_starts_as_newest_and_a_saved_one_loads_again() {
    let root = scan_root();
    let path = root.path().join("settings.json");
    let home = Path::new("/Users/me");
    assert_eq!(
        load_config(EXAMPLE_CONFIG, home).unwrap().default_copy_rule,
        DefaultCopyRule::Newest
    );

    save_config(
        &path,
        &SettingChange::DefaultCopyRule(DefaultCopyRule::Oldest),
        home,
    )
    .unwrap();

    let config = read_config(&path, home).unwrap();
    assert_eq!(config.default_copy_rule, DefaultCopyRule::Oldest);
}

#[test]
fn an_unreadable_settings_file_resets_to_the_example_config() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    fs::write(&path, "{ not json").unwrap();

    let config = reset_config(&path, Path::new("/Users/me")).unwrap();

    assert!(config.never_touch.is_empty());
    assert!(read_config(&path, Path::new("/Users/me")).is_ok());
}

#[test]
fn saved_rules_read_back_unchanged_beside_old_rules() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let old = r#"[{ "name": "Installers", "match": { "extensions": ["dmg"] }, "then": { "trash": true } }]"#;
    fs::write(&path, format!(r#"{{ "config": {{ "rules": {old} }} }}"#)).unwrap();
    let home = Path::new("/Users/me");
    let rules = vec![
        Rule {
            enabled: true,
            words: None,
            matches: RuleMatch {
                name: Some(NameMatch {
                    how: NameHow::Pattern,
                    words: vec!["Screenshot*".into()],
                }),
                extensions: vec!["png".into()],
                ..RuleMatch::default()
            },
            group_by: GroupBy::Folder {
                name: "Screenshots/{month}".into(),
                date: DateField::Changed,
            },
        },
        Rule {
            enabled: true,
            words: Some("sort by date".into()),
            matches: RuleMatch::default(),
            group_by: GroupBy::Date {
                date: DateField::Added,
                by: DateGrouping::Buckets,
            },
        },
    ];

    save_config(&path, &SettingChange::Rules(rules.clone()), home).unwrap();

    let config = read_config(&path, home).unwrap();
    assert_eq!(config.rules, rules);
}

#[test]
fn saving_an_invalid_change_is_refused_and_leaves_the_file_untouched() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let before = "{\n  \"config\": { \"grouping\": { \"smallestFolder\": 3 } }\n}\n";
    fs::write(&path, before).unwrap();
    let home = Path::new("/Users/me");

    let err = save_config(&path, &SettingChange::SmallestFolder(Some(1)), home).unwrap_err();

    assert!(err.message.contains("2 and 10"), "{}", err.message);
    assert_eq!(
        (err.line, err.column),
        (None, None),
        "the refused text was never written"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn saving_one_setting_keeps_the_others_and_other_sections_as_written() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    fs::write(
        &path,
        r#"{
  "recentScanRoots": ["/Users/me/Downloads"],
  "config": {
    "neverTouch": ["~/Keep"],
    "defaultCopyRule": "oldest",
    "grouping": { "smallestFolder": 4 }
  }
}"#,
    )
    .unwrap();
    let home = Path::new("/Users/me");
    // A path is only full on Windows with a drive letter.
    let backup = if cfg!(windows) {
        r"D:\Backup"
    } else {
        "/Volumes/Backup"
    };

    save_config(
        &path,
        &SettingChange::NeverTouch(vec![PathBuf::from("/Users/me/Keep"), PathBuf::from(backup)]),
        home,
    )
    .unwrap();

    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({
            "recentScanRoots": ["/Users/me/Downloads"],
            "config": {
                "neverTouch": ["~/Keep", backup],
                "defaultCopyRule": "oldest",
                "grouping": { "smallestFolder": 4 }
            }
        })
    );
}

#[test]
fn clearing_the_last_grouping_setting_removes_the_grouping_section() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    fs::write(
        &path,
        r#"{ "config": { "grouping": { "smallestFolder": 4 } } }"#,
    )
    .unwrap();
    let home = Path::new("/Users/me");

    let config = save_config(&path, &SettingChange::SmallestFolder(None), home).unwrap();

    assert_eq!(config.grouping.smallest_folder, 2);
    assert!(!fs::read_to_string(&path).unwrap().contains("grouping"));
}

#[test]
fn an_error_in_a_config_section_after_others_is_placed_in_the_whole_file() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    fs::write(
        &path,
        "{\n  \"recentScanRoots\": [],\n  \"config\": {\n    \"grouping\": {\n      \"smallestFolder\": 1\n    }\n  }\n}\n",
    )
    .unwrap();
    let home = Path::new("/Users/me");

    let read = read_config(&path, home).unwrap_err();
    let saved = save_config(&path, &SettingChange::Notifications(true), home).unwrap_err();

    assert_eq!((read.line, read.column), (Some(5), Some(7)));
    assert_eq!(saved, read, "saving reports the same place");
}

#[test]
fn an_error_on_the_line_a_config_section_starts_is_placed_by_its_column_in_the_file() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let text = r#"{ "recentScanRoots": [], "config": { "neverTouch": ["Keep"] } }"#;
    fs::write(&path, text).unwrap();

    let err = read_config(&path, Path::new("/Users/me")).unwrap_err();

    let column = text.find(r#""Keep""#).unwrap() + 1;
    assert_eq!((err.line, err.column), (Some(1), Some(column)));
}

#[test]
fn a_never_touch_path_of_just_a_tilde_is_the_home_folder() {
    let config = load_config(r#"{ "neverTouch": ["~"] }"#, Path::new("/Users/me")).unwrap();

    assert_eq!(config.never_touch, [PathBuf::from("/Users/me")]);
}

#[test]
fn a_describing_model_that_is_not_one_hugging_face_file_is_rejected_with_its_line() {
    let err = error("{\n  \"describingModel\": \"https://example.com/model.gguf\"\n}");

    assert!(err.message.contains("Hugging Face"), "{}", err.message);
    assert_eq!((err.line, err.column), (Some(2), Some(22)));
}

#[test]
fn a_broken_sorting_rule_is_rejected_at_the_sorting_rules_section() {
    let rule = Rule {
        enabled: true,
        words: None,
        matches: RuleMatch {
            extensions: vec![" ".into()],
            ..RuleMatch::default()
        },
        group_by: GroupBy::Folder {
            name: "Stuff".into(),
            date: DateField::Changed,
        },
    };
    let text = format!(
        "{{\n  \"notifications\": true,\n  \"sortingRules\": [{}]\n}}",
        serde_json::to_string(&rule).unwrap()
    );

    let err = error(&text);

    assert!(err.message.contains("extensions"), "{}", err.message);
    assert_eq!((err.line, err.column), (Some(3), Some(3)));
}

#[test]
fn the_existing_folder_threshold_is_saved_as_written() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let home = Path::new("/Users/me");

    let config = save_config(
        &path,
        &SettingChange::ExistingFolderThreshold(Some(0.73)),
        home,
    )
    .unwrap();

    assert_eq!(config.grouping.existing_folder_threshold, 0.73);
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({ "config": { "grouping": { "existingFolderThreshold": 0.73 } } })
    );
}

#[test]
fn clearing_the_describing_model_and_the_rules_removes_their_keys() {
    let folder = scan_root();
    let path = folder.path().join("settings.json");
    let home = Path::new("/Users/me");
    let link = "https://huggingface.co/owner/repo/resolve/main/model.gguf".to_string();
    let rule = Rule {
        enabled: true,
        words: None,
        matches: RuleMatch {
            extensions: vec!["dmg".into()],
            ..RuleMatch::default()
        },
        group_by: GroupBy::Folder {
            name: "Installers".into(),
            date: DateField::Changed,
        },
    };
    save_config(&path, &SettingChange::Notifications(true), home).unwrap();
    let set = save_config(
        &path,
        &SettingChange::DescribingModel(Some(link.clone())),
        home,
    )
    .unwrap();
    save_config(&path, &SettingChange::Rules(vec![rule]), home).unwrap();
    assert_eq!(set.describing_model, Some(link));

    save_config(&path, &SettingChange::DescribingModel(None), home).unwrap();
    let cleared = save_config(&path, &SettingChange::Rules(Vec::new()), home).unwrap();

    assert_eq!(cleared.describing_model, None);
    assert!(cleared.rules.is_empty());
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({ "config": { "notifications": true } })
    );
}
