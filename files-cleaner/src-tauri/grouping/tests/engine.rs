use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, Days, Local, NaiveDate};
use files_cleaner_core::{
    load_config, scan, DateField, DateGrouping, DateMatch, GroupBy, MeaningFolder, NameHow,
    NameMatch, Rule, RuleMatch, ScanResult,
};
use files_cleaner_grouping::{
    analyse, files_to_read, group_by_rules, rule_overlaps, Basis, Card, CardStore, Content,
    Grouping, Input, Models, Question, Settings, SuggestedFolder, Vector,
};

struct FakeModels;

impl Models for FakeModels {
    fn card_model_id(&self) -> String {
        "fake-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "fake-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        let topic = if content.body.contains("lecture") {
            "CS101"
        } else {
            "Banh mi"
        };
        Ok(Card {
            topic: topic.to_string(),
            kind: "notes".to_string(),
            summary: content.body.clone(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                if t.starts_with("CS101") {
                    vec![1.0, 0.0]
                } else {
                    vec![0.0, 1.0]
                }
            })
            .collect())
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        Ok(None)
    }

    fn device(&self) -> Option<String> {
        Some("fake".to_string())
    }
}

#[test]
fn three_files_on_one_topic_make_one_suggested_folder() {
    // Not the system temp folder: on macOS it is under the Protected `/private`.
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["T1T2-2706.txt", "week 2.txt", "notes.md"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(
        root.join("recipe.txt"),
        "A recipe for bread with pickled carrots, pork and fresh herbs.",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let analysis = analyse(
        &input,
        &mut FakeModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let grouping = &analysis.grouping;
    assert_eq!(grouping.folders.len(), 1);
    let folder = &grouping.folders[0];
    assert_eq!(folder.name, "CS101");
    let mut names: Vec<String> = folder
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["T1T2-2706.txt", "notes.md", "week 2.txt"]);
    assert_eq!(folder.existing, None);
    assert_eq!(grouping.ungrouped, [scan.root.join("recipe.txt")]);
}

#[test]
fn a_file_without_an_extension_is_never_a_loose_file() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["T1T2-2706.txt", "week 2.txt", "README"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let analysis = analyse(
        &input,
        &mut FakeModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let readme = scan.root.join("README");
    let grouping = &analysis.grouping;
    assert_eq!(grouping.folders.len(), 1);
    assert!(!grouping.folders[0].files.contains(&readme));
    assert!(!grouping.ungrouped.contains(&readme));
}

/// Every vector points its own way, so only topics can group files.
struct TopicModels {
    embedded: usize,
}

impl Models for TopicModels {
    fn card_model_id(&self) -> String {
        "topic-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "topic-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        let topic = content.body.split('|').next().unwrap_or("").trim();
        Ok(Card {
            topic: topic.to_string(),
            kind: "notes".to_string(),
            summary: String::new(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|_| {
                self.embedded += 1;
                (0..64)
                    .map(|i| if i == self.embedded { 1.0 } else { 0.0 })
                    .collect()
            })
            .collect())
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        let words: Vec<String> = question
            .card
            .topic
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let shares = |t: &String| {
            t.split_whitespace()
                .any(|w| words.contains(&w.to_lowercase()))
        };
        Ok(question
            .folders
            .iter()
            .position(|f| f.topics.iter().any(shares)))
    }

    fn device(&self) -> Option<String> {
        None
    }
}

#[test]
fn topics_sharing_a_mark_group_and_a_named_archive_joins_them() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(root.join("writing.txt"), "IELTS Writing | band descriptors").unwrap();
    fs::write(
        root.join("speaking.txt"),
        "IELTS Speaking | band descriptors",
    )
    .unwrap();
    fs::write(
        root.join("Lab5_Report.txt"),
        "IELTS Reading | matching headings",
    )
    .unwrap();
    fs::write(root.join("Lab5_StudentID.zip"), "not a real archive").unwrap();
    fs::write(root.join("recipe.txt"), "Banh mi | recipe").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let analysis = analyse(
        &input,
        &mut TopicModels { embedded: 0 },
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let grouping = &analysis.grouping;
    assert_eq!(grouping.folders.len(), 1);
    let folder = &grouping.folders[0];
    assert_eq!(folder.name, "IELTS");
    let mut names: Vec<String> = folder
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Lab5_Report.txt",
            "Lab5_StudentID.zip",
            "speaking.txt",
            "writing.txt"
        ]
    );
    assert_eq!(grouping.ungrouped, [scan.root.join("recipe.txt")]);
}

#[test]
fn a_cleared_store_reads_every_file_again() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(root.join("writing.txt"), "IELTS Writing | band descriptors").unwrap();
    fs::write(
        root.join("speaking.txt"),
        "IELTS Speaking | band descriptors",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let embedded = |models: &mut TopicModels| {
        analyse(
            &input,
            models,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        std::mem::take(&mut models.embedded)
    };
    let mut models = TopicModels { embedded: 0 };

    assert_eq!(embedded(&mut models), 2);
    assert_eq!(embedded(&mut models), 0);
    store.clear().unwrap();
    assert_eq!(embedded(&mut models), 2);
}

#[test]
fn files_already_read_are_not_counted_as_files_to_read() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(root.join("writing.txt"), "IELTS Writing | band descriptors").unwrap();
    fs::write(
        root.join("speaking.txt"),
        "IELTS Speaking | band descriptors",
    )
    .unwrap();
    fs::write(root.join("photo.jpg"), "never read").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let mut models = TopicModels { embedded: 0 };
    let never = AtomicBool::new(false);

    assert_eq!(files_to_read(&input, &models, &never).unwrap(), 2);
    analyse(&input, &mut models, &never, &never, |_| {}).unwrap();
    assert_eq!(files_to_read(&input, &models, &never).unwrap(), 0);
}

#[test]
fn a_file_left_out_goes_where_the_model_places_it_and_stays_there_on_regroup() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(root.join("writing.txt"), "IELTS Writing | band descriptors").unwrap();
    fs::write(
        root.join("speaking.txt"),
        "IELTS Speaking | band descriptors",
    )
    .unwrap();
    fs::write(
        root.join("collocations.txt"),
        "English Writing | collocations",
    )
    .unwrap();
    fs::write(root.join("recipe.txt"), "Banh mi | recipe").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let analysis = analyse(
        &input,
        &mut TopicModels { embedded: 0 },
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    for grouping in [
        analysis.grouping.clone(),
        analysis.regroup(&Settings::default()),
    ] {
        assert_eq!(grouping.folders.len(), 1);
        let folder = &grouping.folders[0];
        assert_eq!(folder.name, "IELTS");
        let mut names: Vec<String> = folder
            .files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["collocations.txt", "speaking.txt", "writing.txt"]);
        assert_eq!(grouping.ungrouped, [scan.root.join("recipe.txt")]);
    }
}

struct StopAfter<'a> {
    stop: &'a AtomicBool,
    left: usize,
}

impl Models for StopAfter<'_> {
    fn card_model_id(&self) -> String {
        FakeModels.card_model_id()
    }

    fn embedding_model_id(&self) -> String {
        FakeModels.embedding_model_id()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        self.left -= 1;
        if self.left == 0 {
            self.stop.store(true, Ordering::Relaxed);
        }
        FakeModels.card(content)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        FakeModels.embed(texts)
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        FakeModels.place(question)
    }

    fn device(&self) -> Option<String> {
        FakeModels.device()
    }
}

#[test]
fn stopping_groups_the_files_read_so_far_and_leaves_the_rest_where_they_are() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(root.join(name), format!("{name}: a lecture on sorting")).unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let stop = AtomicBool::new(false);

    let analysis = analyse(
        &input,
        &mut StopAfter {
            stop: &stop,
            left: 2,
        },
        &AtomicBool::new(false),
        &stop,
        |_| {},
    )
    .unwrap();

    let grouping = &analysis.grouping;
    let read: Vec<_> = grouping.summaries.keys().collect();
    assert_eq!(read.len(), 2);
    let mut unread: Vec<_> = scan
        .entries
        .iter()
        .map(|e| &e.path)
        .filter(|p| !read.contains(p))
        .collect();
    unread.sort();
    let left: Vec<_> = grouping
        .ungrouped
        .iter()
        .filter(|p| !read.contains(p))
        .collect();
    assert_eq!(left, unread);
    assert!(grouping
        .folders
        .iter()
        .flat_map(|f| &f.files)
        .all(|p| read.contains(&p)));
}

#[test]
fn clearing_a_damaged_store_starts_it_again() {
    let store_dir = tempfile::tempdir().unwrap();
    fs::write(store_dir.path().join("cards.sqlite"), "not a database").unwrap();

    CardStore::open(store_dir.path()).clear().unwrap();

    assert!(!store_dir.path().join("cards.sqlite").exists());
}

/// As when the LLM finds no topic.
struct TopiclessModels;

impl Models for TopiclessModels {
    fn card_model_id(&self) -> String {
        "topicless-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "topicless-embedding".to_string()
    }

    fn card(&mut self, _: &Content) -> Result<Card, String> {
        Ok(Card {
            topic: String::new(),
            kind: "document".to_string(),
            summary: String::new(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        Ok(None)
    }

    fn device(&self) -> Option<String> {
        None
    }
}

#[test]
fn read_files_sharing_no_topic_stay_where_they_are() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs::write(root.join(name), "Some text about nothing in particular.").unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let analysis = analyse(
        &input,
        &mut TopiclessModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let grouping = &analysis.grouping;
    assert!(grouping.folders.is_empty());
    assert_eq!(grouping.ungrouped.len(), 3);
}

#[test]
fn a_date_rule_sorts_its_files_and_the_rest_group_automatically() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["T1T2-2706.txt", "week 2.txt", "notes.md"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(root.join("today.png"), "").unwrap();
    fs::write(root.join("yesterday.png"), "").unwrap();
    let yesterday_noon = Local::now()
        .date_naive()
        .checked_sub_days(Days::new(1))
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .unwrap();
    fs::File::options()
        .write(true)
        .open(root.join("yesterday.png"))
        .unwrap()
        .set_modified(yesterday_noon.into())
        .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let rules = [Rule {
        enabled: true,
        words: None,
        matches: RuleMatch {
            extensions: vec!["png".into()],
            ..RuleMatch::default()
        },
        group_by: GroupBy::Date {
            date: DateField::Changed,
            by: DateGrouping::Buckets,
        },
    }];

    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &rules,
    };
    let analysis = analyse(
        &input,
        &mut FakeModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let folder = |name: &str| {
        analysis
            .grouping
            .folders
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no folder {name}"))
    };
    assert_eq!(folder("Today").files, [scan.root.join("today.png")]);
    assert_eq!(folder("Yesterday").files, [scan.root.join("yesterday.png")]);
    assert_eq!(folder("Today").basis, Basis::Rule);
    assert_eq!(folder("Today").rule.as_ref(), Some(&rules[0]));
    assert_eq!(folder("CS101").files.len(), 3);
    assert_eq!(analysis.grouping.folders.len(), 3);
}

#[test]
fn a_name_rule_finds_its_word_anywhere_in_any_case_and_accent() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    for name in [
        "Trip to BARAKA.jpg",
        "baraka_2024-final.pdf",
        "Báraka notes.txt",
        "baraka draft.txt",
        "other.txt",
    ] {
        fs::write(root.join(name), "").unwrap();
    }
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let rules = [Rule {
        enabled: true,
        words: None,
        matches: RuleMatch {
            name: Some(NameMatch {
                how: NameHow::Contains,
                words: vec!["baraka".into()],
            }),
            except_names: vec!["Draft".into()],
            ..RuleMatch::default()
        },
        group_by: GroupBy::Folder {
            name: "Baraka".into(),
            date: DateField::Changed,
        },
    }];

    let grouping = group_by_rules(&scan, &rules, false);

    let mut files = grouping.folders[0].files.clone();
    files.sort();
    let mut expected: Vec<_> = [
        "Báraka notes.txt",
        "Trip to BARAKA.jpg",
        "baraka_2024-final.pdf",
    ]
    .iter()
    .map(|n| scan.root.join(n))
    .collect();
    expected.sort();
    assert_eq!(grouping.folders.len(), 1);
    assert_eq!(files, expected);
}

struct PlacingInTrip;

impl Models for PlacingInTrip {
    fn card_model_id(&self) -> String {
        FakeModels.card_model_id()
    }

    fn embedding_model_id(&self) -> String {
        FakeModels.embedding_model_id()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        FakeModels.card(content)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        FakeModels.embed(texts)
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        Ok(question.folders.iter().position(|f| f.name == "Trip"))
    }

    fn device(&self) -> Option<String> {
        FakeModels.device()
    }
}

#[test]
fn a_file_left_out_can_be_placed_in_a_rules_folder_without_reading_its_files() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(root.join("trip plan.txt"), "Where we stay in Da Lat.").unwrap();
    fs::write(root.join("recipe.txt"), "A recipe for bread with pork.").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let rules = [Rule {
        enabled: true,
        words: None,
        matches: RuleMatch {
            name: Some(NameMatch {
                how: NameHow::Contains,
                words: vec!["trip".into()],
            }),
            ..RuleMatch::default()
        },
        group_by: GroupBy::Folder {
            name: "Trip".into(),
            date: DateField::Changed,
        },
    }];
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &rules,
    };

    let analysis = analyse(
        &input,
        &mut PlacingInTrip,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let trip = &analysis.grouping.folders[0];
    assert_eq!(trip.name, "Trip");
    assert_eq!(
        trip.files,
        [
            scan.root.join("trip plan.txt"),
            scan.root.join("recipe.txt")
        ]
    );
    // The Rule's file was never read, so it has no summary.
    assert!(!analysis
        .grouping
        .summaries
        .contains_key(&scan.root.join("trip plan.txt")));
}

#[test]
fn a_rule_matching_files_an_earlier_one_matches_is_found_to_overlap_it() {
    let rule = |matches: RuleMatch, name: &str| Rule {
        enabled: true,
        words: None,
        matches,
        group_by: GroupBy::Folder {
            name: name.into(),
            date: DateField::Changed,
        },
    };
    let rules = [
        rule(
            RuleMatch {
                extensions: vec!["pdf".into()],
                ..RuleMatch::default()
            },
            "Documents",
        ),
        rule(
            RuleMatch {
                extensions: vec!["pdf".into()],
                name: Some(NameMatch {
                    how: NameHow::Contains,
                    words: vec!["invoice".into()],
                }),
                ..RuleMatch::default()
            },
            "Invoices",
        ),
        rule(
            RuleMatch {
                kind: Some("Images".into()),
                ..RuleMatch::default()
            },
            "Pictures",
        ),
    ];

    // "invoice.pdf" fits the first two; no image is a PDF.
    assert_eq!(rule_overlaps(&rules), [None, Some(0), None]);
}

#[test]
fn a_disabled_rules_files_group_automatically() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["T1T2-2706.txt", "week 2.txt", "notes.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let rules = [Rule {
        enabled: false,
        words: None,
        matches: RuleMatch {
            extensions: vec!["txt".into()],
            ..RuleMatch::default()
        },
        group_by: GroupBy::Folder {
            name: "Notes".into(),
            date: DateField::Changed,
        },
    }];
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &rules,
    };

    let analysis = analyse(
        &input,
        &mut FakeModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let folders = &analysis.grouping.folders;
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].name, "CS101");
    assert_eq!(folders[0].files.len(), 3);
    assert_eq!(folders[0].basis, Basis::Topic);
}

struct SubjectModels;

impl Models for SubjectModels {
    fn card_model_id(&self) -> String {
        "fake-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "fake-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        Ok(Card {
            topic: String::new(),
            kind: "notes".to_string(),
            summary: content.body.clone(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let t = t.to_lowercase();
                if t.contains("thesis") {
                    vec![1.0, 0.0, 0.0]
                } else if t.contains("tax") {
                    vec![0.0, 1.0, 0.0]
                } else {
                    vec![0.0, 0.0, 1.0]
                }
            })
            .collect())
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        Ok(None)
    }

    fn device(&self) -> Option<String> {
        None
    }
}

#[test]
fn a_meaning_rule_sends_each_file_to_the_most_like_named_folder_and_a_far_one_stays() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    fs::write(
        root.join("ch1.txt"),
        "Chapter one of my thesis on river ecology.",
    )
    .unwrap();
    fs::write(
        root.join("ch2.txt"),
        "Thesis chapter two: methods and field sites.",
    )
    .unwrap();
    fs::write(
        root.join("return.txt"),
        "Income tax return for 2025 with receipts.",
    )
    .unwrap();
    fs::write(
        root.join("bread.txt"),
        "A recipe for bread with fresh herbs.",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let config = load_config("{}", root).unwrap();
    let scan = scan(root, &config).unwrap();
    let store = CardStore::open(store_dir.path());
    let rules = [Rule {
        enabled: true,
        words: None,
        matches: RuleMatch::default(),
        group_by: GroupBy::Meaning {
            folders: vec![
                MeaningFolder {
                    name: "Thesis".into(),
                    description: None,
                },
                MeaningFolder {
                    name: "Money".into(),
                    description: Some("tax papers".into()),
                },
            ],
        },
    }];
    let input = Input {
        scan: &scan,
        settings: Settings::default(),
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &rules,
    };

    let analysis = analyse(
        &input,
        &mut SubjectModels,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let grouping = &analysis.grouping;
    let folders: Vec<(&str, Vec<String>, Basis)> = grouping
        .folders
        .iter()
        .map(|f| {
            let mut names: Vec<String> = f
                .files
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            names.sort();
            (f.name.as_str(), names, f.basis)
        })
        .collect();
    assert_eq!(
        folders,
        [
            (
                "Thesis",
                vec!["ch1.txt".into(), "ch2.txt".into()],
                Basis::Rule
            ),
            ("Money", vec!["return.txt".into()], Basis::Rule),
        ]
    );
    assert_eq!(grouping.ungrouped, [scan.root.join("bread.txt")]);
}

fn scan_folder() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
    fs::create_dir_all(&base).unwrap();
    tempfile::Builder::new()
        .prefix("scan-")
        .tempdir_in(&base)
        .unwrap()
}

fn scanned(root: &Path) -> ScanResult {
    scan(root, &load_config("{}", root).unwrap()).unwrap()
}

fn grouped(
    scan: &ScanResult,
    store: &CardStore,
    rules: &[Rule],
    models: &mut dyn Models,
    stop: &AtomicBool,
) -> Grouping {
    let input = Input {
        scan,
        settings: Settings::default(),
        store,
        pdfium: None,
        tessdata: None,
        rules,
    };
    analyse(&input, models, &AtomicBool::new(false), stop, |_| {})
        .unwrap()
        .grouping
}

fn file_names(files: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn folder_named<'a>(grouping: &'a Grouping, name: &str) -> &'a SuggestedFolder {
    grouping
        .folders
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no folder {name}"))
}

fn rule(matches: RuleMatch, group_by: GroupBy) -> Rule {
    Rule {
        enabled: true,
        words: None,
        matches,
        group_by,
    }
}

fn into_folder(name: &str) -> GroupBy {
    GroupBy::Folder {
        name: name.into(),
        date: DateField::Changed,
    }
}

fn days_ago(days: i64) -> NaiveDate {
    Local::now().date_naive() - chrono::Duration::days(days)
}

fn changed_on(path: &Path, date: NaiveDate) {
    let noon = date
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(noon.into())
        .unwrap();
}

/// Whether the second Rule is found to overlap the first.
fn overlap(first: RuleMatch, second: RuleMatch) -> bool {
    let rules = [
        rule(first, into_folder("First")),
        rule(second, into_folder("Second")),
    ];
    rule_overlaps(&rules)[1] == Some(0)
}

fn named(how: NameHow, word: &str) -> RuleMatch {
    RuleMatch {
        name: Some(NameMatch {
            how,
            words: vec![word.into()],
        }),
        ..RuleMatch::default()
    }
}

#[test]
fn rules_overlap_by_kind_unless_their_kinds_and_extensions_rule_each_other_out() {
    let kind = |k: &str| RuleMatch {
        kind: Some(k.into()),
        ..RuleMatch::default()
    };
    let extensions = |e: &[&str]| RuleMatch {
        extensions: e.iter().map(|e| e.to_string()).collect(),
        ..RuleMatch::default()
    };
    let cases = [
        (
            "same kind, any case",
            kind("Images"),
            kind(" images "),
            true,
        ),
        ("different kinds", kind("Images"), kind("Documents"), false),
        (
            "a kind and one of its extensions",
            kind("Images"),
            extensions(&["JPG"]),
            true,
        ),
        (
            "a kind and none of its extensions",
            kind("Images"),
            extensions(&["pdf"]),
            false,
        ),
        (
            "extensions shared, dot or not",
            extensions(&[".pdf", "doc"]),
            extensions(&["PDF"]),
            true,
        ),
        (
            "no extension shared",
            extensions(&["pdf"]),
            extensions(&["png"]),
            false,
        ),
        (
            "no kind matches every kind",
            RuleMatch::default(),
            kind("Images"),
            true,
        ),
    ];

    for (case, first, second, expected) in cases {
        assert_eq!(overlap(first, second), expected, "{case}");
    }
}

#[test]
fn date_rules_overlap_only_where_their_days_meet() {
    let date = |field: DateField, within: Option<u32>, older: Option<u32>| RuleMatch {
        date: Some(DateMatch {
            field,
            within_days: within,
            older_than_days: older,
        }),
        ..RuleMatch::default()
    };
    let within_7 = || date(DateField::Changed, Some(7), None);
    let cases = [
        (
            "older than 6 meets within 7 at day 7",
            date(DateField::Changed, None, Some(6)),
            true,
        ),
        (
            "older than 7 starts after within 7 ends",
            date(DateField::Changed, None, Some(7)),
            false,
        ),
        (
            "older than 8 is further still",
            date(DateField::Changed, None, Some(8)),
            false,
        ),
        (
            "a date added may be any date changed",
            date(DateField::Added, None, Some(7)),
            true,
        ),
        (
            "within 3 lies inside within 7",
            date(DateField::Changed, Some(3), None),
            true,
        ),
    ];

    for (case, other, expected) in cases {
        assert_eq!(overlap(within_7(), other), expected, "{case}");
    }
}

#[test]
fn size_rules_overlap_only_where_their_sizes_meet() {
    let at_most_100 = || RuleMatch {
        max_size: Some(100),
        ..RuleMatch::default()
    };
    let at_least = |min: u64| RuleMatch {
        min_size: Some(min),
        ..RuleMatch::default()
    };

    assert!(overlap(at_most_100(), at_least(99)), "one byte below");
    assert!(overlap(at_most_100(), at_least(100)), "exactly at");
    assert!(!overlap(at_most_100(), at_least(101)), "one byte above");
}

#[test]
fn name_rules_are_apart_only_when_their_words_can_never_fit_one_name() {
    let cases = [
        (
            "two different whole names",
            named(NameHow::Is, "report"),
            named(NameHow::Is, "invoice"),
            false,
        ),
        (
            "one whole name",
            named(NameHow::Is, "Report"),
            named(NameHow::Is, "report"),
            true,
        ),
        (
            "a whole name and its stem with more",
            named(NameHow::Is, "report"),
            named(NameHow::Is, "report final"),
            true,
        ),
        (
            "starts that differ",
            named(NameHow::StartsWith, "inv"),
            named(NameHow::StartsWith, "rep"),
            false,
        ),
        (
            "one start inside the other",
            named(NameHow::StartsWith, "inv"),
            named(NameHow::StartsWith, "invoice"),
            true,
        ),
        (
            "a word and a pattern",
            named(NameHow::Is, "report"),
            named(NameHow::Pattern, "x*"),
            true,
        ),
        (
            "a word inside a name",
            named(NameHow::Contains, "invoice"),
            named(NameHow::Contains, "tax"),
            true,
        ),
    ];

    for (case, first, second, expected) in cases {
        assert_eq!(overlap(first, second), expected, "{case}");
    }
}

#[test]
fn a_rule_leaving_out_every_word_of_another_is_apart_from_it_but_not_from_a_pattern() {
    let except_draft = || RuleMatch {
        except_names: vec!["Draft".into()],
        ..RuleMatch::default()
    };

    assert!(!overlap(named(NameHow::Contains, "draft"), except_draft()));
    assert!(!overlap(
        except_draft(),
        named(NameHow::StartsWith, "draft_")
    ));
    assert!(overlap(named(NameHow::Pattern, "draft*"), except_draft()));
}

#[test]
fn a_within_days_rule_takes_files_up_to_and_including_that_many_days_old() {
    let dir = scan_folder();
    let root = dir.path();
    for days in [2, 3, 4] {
        let path = root.join(format!("{days} days.txt"));
        fs::write(&path, "").unwrap();
        changed_on(&path, days_ago(days));
    }
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch {
            date: Some(DateMatch {
                field: DateField::Changed,
                within_days: Some(3),
                older_than_days: None,
            }),
            ..RuleMatch::default()
        },
        into_folder("Recent"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Recent").files),
        ["2 days.txt", "3 days.txt"]
    );
}

#[test]
fn an_older_than_days_rule_takes_only_files_more_than_that_many_days_old() {
    let dir = scan_folder();
    let root = dir.path();
    for days in [2, 3, 4] {
        let path = root.join(format!("{days} days.txt"));
        fs::write(&path, "").unwrap();
        changed_on(&path, days_ago(days));
    }
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch {
            date: Some(DateMatch {
                field: DateField::Changed,
                within_days: None,
                older_than_days: Some(3),
            }),
            ..RuleMatch::default()
        },
        into_folder("Old"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Old").files),
        ["4 days.txt"]
    );
}

#[test]
fn a_size_rule_takes_files_exactly_at_its_smallest_and_largest_sizes() {
    let dir = scan_folder();
    let root = dir.path();
    for size in [9, 10, 11, 19, 20, 21] {
        fs::write(root.join(format!("{size} bytes.txt")), "x".repeat(size)).unwrap();
    }
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch {
            min_size: Some(10),
            max_size: Some(20),
            ..RuleMatch::default()
        },
        into_folder("Mid"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Mid").files),
        [
            "10 bytes.txt",
            "11 bytes.txt",
            "19 bytes.txt",
            "20 bytes.txt"
        ]
    );
}

#[test]
fn date_buckets_put_each_file_by_its_distance_from_today() {
    let dir = scan_folder();
    let root = dir.path();
    let today = Local::now().date_naive();
    let monday = today - chrono::Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let mut expected = vec![
        ("tomorrow", days_ago(-1), "Today"),
        ("today", today, "Today"),
        ("yesterday", days_ago(1), "Yesterday"),
        ("last year", days_ago(400), "Older"),
    ];
    // Today and yesterday come first, so the week's and month's edges are
    // only checked when they are further back.
    if today - monday >= chrono::Duration::days(2) {
        expected.push(("monday", monday, "This week"));
    }
    let sunday = monday - chrono::Duration::days(1);
    if today - sunday >= chrono::Duration::days(2) {
        let bucket = if sunday.month() == today.month() {
            "This month"
        } else {
            "Older"
        };
        expected.push(("sunday before", sunday, bucket));
    }
    let first_of_month = today.with_day(1).unwrap();
    if first_of_month < monday && today - first_of_month >= chrono::Duration::days(2) {
        expected.push(("first of month", first_of_month, "This month"));
    }
    let last_of_last_month = first_of_month - chrono::Duration::days(1);
    if last_of_last_month < monday {
        expected.push(("end of last month", last_of_last_month, "Older"));
    }
    for (name, date, _) in &expected {
        let path = root.join(format!("{name}.txt"));
        fs::write(&path, "").unwrap();
        changed_on(&path, *date);
    }
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch::default(),
        GroupBy::Date {
            date: DateField::Changed,
            by: DateGrouping::Buckets,
        },
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    for (name, _, bucket) in expected {
        let file = scan.root.join(format!("{name}.txt"));
        assert!(
            folder_named(&grouping, bucket).files.contains(&file),
            "{name} should be in {bucket}"
        );
    }
}

#[test]
fn a_folder_name_with_year_month_and_day_nests_the_file_by_its_date() {
    let dir = scan_folder();
    let root = dir.path();
    let path = root.join("beach.png");
    fs::write(&path, "").unwrap();
    changed_on(&path, NaiveDate::from_ymd_opt(2025, 3, 14).unwrap());
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch::default(),
        into_folder("Photos/{year}/{month}/{day}"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        folder_named(&grouping, "Photos/2025/2025-03/2025-03-14").files,
        [scan.root.join("beach.png")]
    );
}

#[test]
fn except_words_leave_out_a_file_whatever_its_case_accents_or_separators() {
    let dir = scan_folder();
    let root = dir.path();
    for name in [
        "Report_FINAL-copy.pdf",
        "ban nhap 2.pdf",
        "Report final.pdf",
        "notes.pdf",
    ] {
        fs::write(root.join(name), "").unwrap();
    }
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch {
            extensions: vec!["pdf".into()],
            except_names: vec!["final copy".into(), "Bản nháp".into()],
            ..RuleMatch::default()
        },
        into_folder("Papers"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Papers").files),
        ["Report final.pdf", "notes.pdf"]
    );
}

#[test]
fn a_star_in_a_name_pattern_stands_for_any_characters_or_none() {
    let dir = scan_folder();
    let root = dir.path();
    for name in [
        "Screenshot 2024-01-02.png",
        "screenshot.png",
        "My Screenshot.png",
    ] {
        fs::write(root.join(name), "").unwrap();
    }
    let scan = scanned(root);
    let rules = [rule(
        named(NameHow::Pattern, "Screenshot*"),
        into_folder("Screenshots"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Screenshots").files),
        ["Screenshot 2024-01-02.png", "screenshot.png"]
    );
}

#[test]
fn a_question_mark_in_a_name_pattern_stands_for_exactly_one_character() {
    let dir = scan_folder();
    let root = dir.path();
    for name in ["IMG_1234.jpg", "IMG_123.jpg", "IMG_12345.jpg"] {
        fs::write(root.join(name), "").unwrap();
    }
    let scan = scanned(root);
    let rules = [rule(
        named(NameHow::Pattern, "IMG_????"),
        into_folder("Camera"),
    )];

    let grouping = group_by_rules(&scan, &rules, false);

    assert_eq!(
        file_names(&folder_named(&grouping, "Camera").files),
        ["IMG_1234.jpg"]
    );
}

/// A draft is as close to both folders, so only the LLM can choose; it picks
/// "Research".
struct TieModels<'a> {
    stop_after_asking: Option<&'a AtomicBool>,
    asked: Vec<(String, Vec<String>)>,
}

impl Models for TieModels<'_> {
    fn card_model_id(&self) -> String {
        "tie-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "tie-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        Ok(Card {
            topic: String::new(),
            kind: "notes".to_string(),
            summary: content.body.clone(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let t = t.to_lowercase();
                if t.contains("draft") {
                    vec![1.0, 1.0, 0.0]
                } else if t.contains("thesis") {
                    vec![1.0, 0.0, 0.0]
                } else if t.contains("research") {
                    vec![0.0, 1.0, 0.0]
                } else {
                    vec![0.0, 0.0, 1.0]
                }
            })
            .collect())
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        self.asked.push((
            question.file_name.clone(),
            question.folders.iter().map(|f| f.name.clone()).collect(),
        ));
        if let Some(stop) = self.stop_after_asking {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(question.folders.iter().position(|f| f.name == "Research"))
    }

    fn device(&self) -> Option<String> {
        None
    }
}

fn thesis_or_research() -> Rule {
    rule(
        RuleMatch::default(),
        GroupBy::Meaning {
            folders: vec![
                MeaningFolder {
                    name: "Thesis".into(),
                    description: None,
                },
                MeaningFolder {
                    name: "Research".into(),
                    description: None,
                },
            ],
        },
    )
}

#[test]
fn a_meaning_rule_with_no_one_folder_closest_asks_the_model_where_the_file_goes() {
    let dir = scan_folder();
    let root = dir.path();
    fs::write(
        root.join("draft.txt"),
        "A rough draft of the second chapter.",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let mut models = TieModels {
        stop_after_asking: None,
        asked: Vec::new(),
    };

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[thesis_or_research()],
        &mut models,
        &AtomicBool::new(false),
    );

    assert_eq!(
        models.asked,
        [(
            "draft.txt".to_string(),
            vec!["Thesis".to_string(), "Research".to_string()]
        )]
    );
    let research = folder_named(&grouping, "Research");
    assert_eq!(research.files, [scan.root.join("draft.txt")]);
    assert_eq!(research.basis, Basis::Rule);
}

#[test]
fn stopping_during_meaning_sorting_keeps_what_was_sorted() {
    let dir = scan_folder();
    let root = dir.path();
    fs::write(
        root.join("draft 1.txt"),
        "A rough draft of the second chapter.",
    )
    .unwrap();
    fs::write(
        root.join("draft 2.txt"),
        "Another rough draft of the third chapter.",
    )
    .unwrap();
    fs::write(
        root.join("thesis.txt"),
        "Thesis chapter one on river ecology.",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let stop = AtomicBool::new(false);
    let mut models = TieModels {
        stop_after_asking: Some(&stop),
        asked: Vec::new(),
    };

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[thesis_or_research()],
        &mut models,
        &stop,
    );

    assert_eq!(models.asked.len(), 1);
    assert_eq!(
        folder_named(&grouping, "Research").files,
        [scan.root.join("draft 1.txt")]
    );
    assert_eq!(
        folder_named(&grouping, "Thesis").files,
        [scan.root.join("thesis.txt")]
    );
    assert_eq!(grouping.ungrouped, [scan.root.join("draft 2.txt")]);
}

#[test]
fn a_meaning_rule_with_no_folders_proposes_them_from_its_files_topics() {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(root.join("recipe.txt"), "A recipe for bread with pork.").unwrap();
    fs::create_dir(root.join("cs101")).unwrap();
    fs::write(root.join("cs101/board.png"), "").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch::default(),
        GroupBy::Meaning { folders: vec![] },
    )];

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &rules,
        &mut FakeModels,
        &AtomicBool::new(false),
    );

    let cs101 = folder_named(&grouping, "CS101");
    assert_eq!(
        file_names(&cs101.files),
        ["week 1.txt", "week 2.txt", "week 3.txt"]
    );
    assert_eq!(cs101.basis, Basis::Rule);
    assert_eq!(cs101.existing, Some(scan.root.join("cs101")));
    assert_eq!(grouping.ungrouped, [scan.root.join("recipe.txt")]);
}

struct PlacingInRecipes;

impl Models for PlacingInRecipes {
    fn card_model_id(&self) -> String {
        FakeModels.card_model_id()
    }

    fn embedding_model_id(&self) -> String {
        FakeModels.embedding_model_id()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        FakeModels.card(content)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        FakeModels.embed(texts)
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        Ok(question
            .folders
            .iter()
            .position(|f| f.existing && f.name == "Recipes"))
    }

    fn device(&self) -> Option<String> {
        FakeModels.device()
    }
}

#[test]
fn a_file_left_out_can_be_placed_in_an_existing_subfolder() {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(root.join("bread.txt"), "A recipe for bread with pork.").unwrap();
    fs::create_dir(root.join("Recipes")).unwrap();
    fs::write(root.join("Recipes/pho.txt"), "Beef broth with star anise.").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[],
        &mut PlacingInRecipes,
        &AtomicBool::new(false),
    );

    let recipes = folder_named(&grouping, "Recipes");
    assert_eq!(recipes.files, [scan.root.join("bread.txt")]);
    assert_eq!(recipes.basis, Basis::Existing);
    assert_eq!(recipes.existing, Some(scan.root.join("Recipes")));
}

/// As when the LLM fails to answer.
struct FailingToPlace {
    asked: usize,
}

impl Models for FailingToPlace {
    fn card_model_id(&self) -> String {
        FakeModels.card_model_id()
    }

    fn embedding_model_id(&self) -> String {
        FakeModels.embedding_model_id()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        FakeModels.card(content)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        FakeModels.embed(texts)
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        self.asked += 1;
        Err("the model gave up".to_string())
    }

    fn device(&self) -> Option<String> {
        FakeModels.device()
    }
}

#[test]
fn a_file_the_model_cant_place_is_left_where_it_is_and_asked_about_again_next_time() {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(root.join("recipe.txt"), "A recipe for bread with pork.").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let store = CardStore::open(store_dir.path());
    let scan = scanned(root);
    let mut models = FailingToPlace { asked: 0 };

    for _ in 0..2 {
        let grouping = grouped(&scan, &store, &[], &mut models, &AtomicBool::new(false));
        assert_eq!(grouping.ungrouped, [scan.root.join("recipe.txt")]);
        assert_eq!(folder_named(&grouping, "CS101").files.len(), 3);
    }
    assert_eq!(models.asked, 2);
}

#[test]
fn two_suggested_folders_with_the_same_name_get_different_names() {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::write(root.join("diagram.png"), "").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let rules = [rule(
        RuleMatch {
            extensions: vec!["png".into()],
            ..RuleMatch::default()
        },
        into_folder("CS101"),
    )];

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &rules,
        &mut FakeModels,
        &AtomicBool::new(false),
    );

    assert_eq!(
        folder_named(&grouping, "CS101").files,
        [scan.root.join("diagram.png")]
    );
    assert_eq!(folder_named(&grouping, "CS101 (1)").files.len(), 3);
}

/// As when the LLM fails on one file.
struct FailingCardFor(&'static str);

impl Models for FailingCardFor {
    fn card_model_id(&self) -> String {
        FakeModels.card_model_id()
    }

    fn embedding_model_id(&self) -> String {
        FakeModels.embedding_model_id()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        if content.body.starts_with(self.0) {
            return Err("the model gave up".to_string());
        }
        FakeModels.card(content)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        FakeModels.embed(texts)
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        FakeModels.place(question)
    }

    fn device(&self) -> Option<String> {
        FakeModels.device()
    }
}

#[test]
fn a_file_whose_card_failed_is_counted_as_left_out() {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt", "broken.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);

    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[],
        &mut FailingCardFor("broken.txt"),
        &AtomicBool::new(false),
    );

    let broken = scan.root.join("broken.txt");
    assert_eq!(grouping.ungrouped, std::slice::from_ref(&broken));
    assert_eq!(
        file_names(&folder_named(&grouping, "CS101").files),
        ["week 1.txt", "week 2.txt", "week 3.txt"]
    );
    assert!(!grouping.summaries.contains_key(&broken));
}

/// Every file looks alike, so only how many share a topic decides whether
/// their group is named.
struct AlikeModels;

impl Models for AlikeModels {
    fn card_model_id(&self) -> String {
        "alike-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "alike-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        let topic = content.body.split('|').next().unwrap_or("").trim();
        Ok(Card {
            topic: topic.to_string(),
            kind: "notes".to_string(),
            summary: String::new(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        Ok(None)
    }

    fn device(&self) -> Option<String> {
        None
    }
}

fn folders_for_topics(topics: &[&str]) -> Vec<String> {
    let dir = scan_folder();
    let root = dir.path();
    for (i, topic) in topics.iter().enumerate() {
        fs::write(
            root.join(format!("file {i}.txt")),
            format!("{topic} | notes from a class on this subject, part {i}"),
        )
        .unwrap();
    }
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[],
        &mut AlikeModels,
        &AtomicBool::new(false),
    );
    grouping.folders.iter().map(|f| f.name.clone()).collect()
}

#[test]
fn a_group_is_named_by_a_topic_only_when_at_least_half_its_files_share_it() {
    assert!(
        folders_for_topics(&["Alpha", "Alpha", "Beta", "Gamma", "Delta"]).is_empty(),
        "2 of 5 is under half"
    );
    assert_eq!(
        folders_for_topics(&["Alpha", "Alpha", "Beta", "Gamma"]),
        ["Alpha"],
        "2 of 4 is exactly half"
    );
    assert_eq!(
        folders_for_topics(&["Alpha", "Alpha", "Beta"]),
        ["Alpha"],
        "2 of 3 is over half"
    );
}

#[test]
fn a_group_is_named_by_a_topic_only_when_at_least_two_files_share_it() {
    assert!(
        folders_for_topics(&["Alpha", "Beta"]).is_empty(),
        "one file is under two"
    );
    assert_eq!(
        folders_for_topics(&["Alpha", "Alpha"]),
        ["Alpha"],
        "exactly two"
    );
    assert_eq!(
        folders_for_topics(&["Alpha", "Alpha", "Alpha"]),
        ["Alpha"],
        "three is over two"
    );
}

/// The Meaning folders "Thesis" and "Research" sit on their own axes, so a
/// file's similarity to each is set by `file` alone.
struct ScoredModels {
    file: Vector,
    asked: Vec<String>,
}

impl Models for ScoredModels {
    fn card_model_id(&self) -> String {
        "scored-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "scored-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        Ok(Card {
            topic: String::new(),
            kind: "notes".to_string(),
            summary: content.body.clone(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let t = t.to_lowercase();
                if t.contains("thesis") {
                    vec![1.0, 0.0, 0.0]
                } else if t.contains("research") {
                    vec![0.0, 1.0, 0.0]
                } else {
                    self.file.clone()
                }
            })
            .collect())
    }

    fn place(&mut self, question: &Question) -> Result<Option<usize>, String> {
        self.asked.push(question.file_name.clone());
        Ok(question.folders.iter().position(|f| f.name == "Research"))
    }

    fn device(&self) -> Option<String> {
        None
    }
}

fn scoring(thesis: f32, research: f32) -> Vector {
    vec![
        thesis,
        research,
        (1.0 - thesis * thesis - research * research).sqrt(),
    ]
}

/// The Grouping, the files the LLM was asked about, and the draft's path.
fn sorted_by_meaning(file: Vector, rule: Rule) -> (Grouping, Vec<String>, PathBuf) {
    let dir = scan_folder();
    fs::write(
        dir.path().join("draft.txt"),
        "A rough draft of chapter two.",
    )
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(dir.path());
    let mut models = ScoredModels {
        file,
        asked: Vec::new(),
    };
    let grouping = grouped(
        &scan,
        &CardStore::open(store_dir.path()),
        &[rule],
        &mut models,
        &AtomicBool::new(false),
    );
    (grouping, models.asked, scan.root.join("draft.txt"))
}

fn thesis_only() -> Rule {
    rule(
        RuleMatch::default(),
        GroupBy::Meaning {
            folders: vec![MeaningFolder {
                name: "Thesis".into(),
                description: None,
            }],
        },
    )
}

#[test]
fn a_file_joins_a_meaning_folder_from_a_similarity_of_one_half_and_stays_just_under_it() {
    let (grouping, _, draft) = sorted_by_meaning(scoring(0.51, 0.0), thesis_only());
    assert_eq!(folder_named(&grouping, "Thesis").files, [draft]);

    let (grouping, _, draft) = sorted_by_meaning(scoring(0.49, 0.0), thesis_only());
    assert!(grouping.folders.is_empty());
    assert_eq!(grouping.ungrouped, [draft]);
}

#[test]
fn two_meaning_folders_tie_when_their_similarities_are_less_than_three_hundredths_apart() {
    let (grouping, asked, draft) = sorted_by_meaning(scoring(0.7, 0.672), thesis_or_research());
    assert_eq!(asked, ["draft.txt"]);
    assert_eq!(folder_named(&grouping, "Research").files, [draft]);

    let (grouping, asked, draft) = sorted_by_meaning(scoring(0.7, 0.668), thesis_or_research());
    assert!(asked.is_empty());
    assert_eq!(folder_named(&grouping, "Thesis").files, [draft]);
}

/// Lecture notes get the topic CS101 on one axis; anything else is the
/// "archive" subfolder's file, at `archive`.
struct ArchiveModels {
    archive: Vector,
}

impl Models for ArchiveModels {
    fn card_model_id(&self) -> String {
        "archive-card".to_string()
    }

    fn embedding_model_id(&self) -> String {
        "archive-embedding".to_string()
    }

    fn card(&mut self, content: &Content) -> Result<Card, String> {
        let topic = if content.body.contains("lecture") {
            "CS101"
        } else {
            "Archive"
        };
        Ok(Card {
            topic: topic.to_string(),
            kind: "notes".to_string(),
            summary: content.body.clone(),
        })
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vector>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                if t.starts_with("CS101") {
                    vec![1.0, 0.0]
                } else {
                    self.archive.clone()
                }
            })
            .collect())
    }

    fn place(&mut self, _: &Question) -> Result<Option<usize>, String> {
        Ok(None)
    }

    fn device(&self) -> Option<String> {
        None
    }
}

/// The subfolder the CS101 folder is matched to, if any, and the "archive"
/// subfolder's path.
fn cs101_matched_beside_an_archive(archive_similarity: f32) -> (Option<PathBuf>, PathBuf) {
    let dir = scan_folder();
    let root = dir.path();
    let text = "Week one lecture on algorithms, sorting and searching with worked examples.";
    for name in ["week 1.txt", "week 2.txt", "week 3.txt"] {
        fs::write(root.join(name), format!("{name}: {text}")).unwrap();
    }
    fs::create_dir(root.join("archive")).unwrap();
    fs::write(root.join("archive/old.txt"), "Old notes kept for later.").unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let scan = scanned(root);
    let store = CardStore::open(store_dir.path());
    let input = Input {
        scan: &scan,
        settings: Settings {
            existing_folder_threshold: 0.86,
            ..Settings::default()
        },
        store: &store,
        pdfium: None,
        tessdata: None,
        rules: &[],
    };
    let mut models = ArchiveModels {
        archive: vec![
            archive_similarity,
            (1.0 - archive_similarity * archive_similarity).sqrt(),
        ],
    };

    let analysis = analyse(
        &input,
        &mut models,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    let cs101 = folder_named(&analysis.grouping, "CS101");
    (cs101.existing.clone(), scan.root.join("archive"))
}

#[test]
fn a_suggested_folder_matches_a_subfolder_from_the_existing_folder_threshold_and_not_just_under_it()
{
    let (existing, archive) = cs101_matched_beside_an_archive(0.861);
    assert_eq!(existing, Some(archive));

    let (existing, _) = cs101_matched_beside_an_archive(0.859);
    assert_eq!(existing, None);
}
