use files_cleaner_core::{
    rule_problem, DateField, DateMatch, GroupBy, MeaningFolder, NameHow, NameMatch, Rule, RuleMatch,
};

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
        name: name.to_string(),
        date: DateField::Changed,
    }
}

fn by_meaning(names: &[&str]) -> GroupBy {
    GroupBy::Meaning {
        folders: names
            .iter()
            .map(|name| MeaningFolder {
                name: name.to_string(),
                description: None,
            })
            .collect(),
    }
}

fn sizes(min: u64, max: u64) -> RuleMatch {
    RuleMatch {
        min_size: Some(min),
        max_size: Some(max),
        ..RuleMatch::default()
    }
}

fn extensions(extensions: &[&str]) -> RuleMatch {
    RuleMatch {
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        ..RuleMatch::default()
    }
}

fn name_words(words: &[&str]) -> RuleMatch {
    RuleMatch {
        name: Some(NameMatch {
            how: NameHow::Contains,
            words: words.iter().map(|w| w.to_string()).collect(),
        }),
        ..RuleMatch::default()
    }
}

fn except_words(words: &[&str]) -> RuleMatch {
    RuleMatch {
        except_names: words.iter().map(|w| w.to_string()).collect(),
        ..RuleMatch::default()
    }
}

fn date(within_days: Option<u32>, older_than_days: Option<u32>) -> RuleMatch {
    RuleMatch {
        date: Some(DateMatch {
            field: DateField::Changed,
            within_days,
            older_than_days,
        }),
        ..RuleMatch::default()
    }
}

#[test]
fn every_invalid_rule_is_refused_with_a_reason_and_one_just_inside_each_limit_is_not() {
    let any = RuleMatch::default;
    let rows = [
        (
            "smallest size above the largest",
            rule(sizes(11, 10), GroupBy::Kind),
            Some("a Rule's smallest size must not be above its largest"),
        ),
        (
            "smallest size equal to the largest",
            rule(sizes(10, 10), GroupBy::Kind),
            None,
        ),
        (
            "an empty extension",
            rule(extensions(&["jpg", ""]), GroupBy::Kind),
            Some("a Rule's extensions must not be empty"),
        ),
        (
            "an extension that is only a dot",
            rule(extensions(&["."]), GroupBy::Kind),
            Some("a Rule's extensions must not be empty"),
        ),
        (
            "a one-letter extension with its dot",
            rule(extensions(&[".c"]), GroupBy::Kind),
            None,
        ),
        (
            "an empty name word",
            rule(name_words(&["trip", "  "]), GroupBy::Kind),
            Some("a Rule's name words must not be empty"),
        ),
        (
            "a name match with no words",
            rule(name_words(&[]), GroupBy::Kind),
            Some("a Rule's name words must not be empty"),
        ),
        (
            "a one-letter name word",
            rule(name_words(&["a"]), GroupBy::Kind),
            None,
        ),
        (
            "an empty except-word",
            rule(except_words(&[""]), GroupBy::Kind),
            Some("a Rule's name words must not be empty"),
        ),
        (
            "a one-letter except-word",
            rule(except_words(&["x"]), GroupBy::Kind),
            None,
        ),
        (
            "a date with no days",
            rule(date(None, None), GroupBy::Kind),
            Some("a Rule's date needs a number of days"),
        ),
        (
            "a date of today only",
            rule(date(Some(0), None), GroupBy::Kind),
            None,
        ),
        (
            "a date older than no days",
            rule(date(None, Some(0)), GroupBy::Kind),
            None,
        ),
        (
            "a folder template with an empty part",
            rule(any(), into_folder("Photos//{year}")),
            Some("\u{201c}Photos//{year}\u{201d} can't be a folder name"),
        ),
        (
            "a folder template going up a folder",
            rule(any(), into_folder("Photos/..")),
            Some("\u{201c}Photos/..\u{201d} can't be a folder name"),
        ),
        (
            "a folder template of dates, nested",
            rule(any(), into_folder("Photos/{year}/{month}/{day}")),
            None,
        ),
        (
            "an unsafe meaning folder",
            rule(any(), by_meaning(&["Taxes", " ... "])),
            Some("\u{201c}...\u{201d} can't be a folder name"),
        ),
        (
            "a meaning folder whose trailing dot is dropped",
            rule(any(), by_meaning(&["Taxes."])),
            None,
        ),
        (
            "a meaning folder named twice",
            rule(any(), by_meaning(&["Taxes", " taxes "])),
            Some("\u{201c}taxes\u{201d} is named twice"),
        ),
        (
            "meaning folders named apart",
            rule(any(), by_meaning(&["Taxes", "Tax"])),
            None,
        ),
        (
            "meaning folders proposed from the files",
            rule(any(), by_meaning(&[])),
            None,
        ),
    ];
    for (case, rule, expected) in rows {
        assert_eq!(rule_problem(&rule).as_deref(), expected, "{case}");
    }
}
