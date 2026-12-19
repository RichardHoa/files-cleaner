//! Names that differ only in letter case count as taken on every OS, since
//! disks move between machines.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// An unreadable folder has no names taken: it may not exist yet.
pub fn names_in(folder: &Path) -> HashSet<String> {
    let Ok(children) = fs::read_dir(folder) else {
        return HashSet::new();
    };
    children
        .flatten()
        .map(|child| child.file_name().to_string_lossy().to_lowercase())
        .collect()
}

/// Counts on from a suffix already there: `notes (1).pptx` becomes `notes
/// (2).pptx`.
pub fn free_name(name: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(&name.to_lowercase()) {
        return name.to_string();
    }
    let (stem, extension) = split_extension(name);
    let (base, first) = strip_suffix(stem)
        .and_then(|(base, n)| Some((base, n.checked_add(1)?)))
        .unwrap_or((stem, 1));
    // At u64::MAX there's no counting on, so the whole stem gets a suffix of
    // its own.
    (first..=u64::MAX)
        .map(|n| format!("{base} ({n}){extension}"))
        .chain((1..).map(|n| format!("{stem} ({n}){extension}")))
        .find(|candidate| !taken.contains(&candidate.to_lowercase()))
        .expect("there is always a free suffix")
}

/// A folder has no extension, so `v1.2` becomes `v1.2 (1)`, not `v1 (1).2`.
pub fn free_folder_name(name: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(&name.to_lowercase()) {
        return name.to_string();
    }
    (1..)
        .map(|n| format!("{name} ({n})"))
        .find(|candidate| !taken.contains(&candidate.to_lowercase()))
        .expect("there is always a free suffix")
}

/// A leading dot marks a hidden file, so it doesn't start an extension.
pub fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

fn strip_suffix(stem: &str) -> Option<(&str, u64)> {
    let inner = stem.strip_suffix(')')?;
    let open = inner.rfind(" (")?;
    let digits = &inner[open + 2..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((&inner[..open], digits.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Namer = fn(&str, &HashSet<String>) -> String;

    #[test]
    fn a_clashing_name_gets_the_first_free_suffix() {
        let file: Namer = free_name;
        let folder: Namer = free_folder_name;
        // `taken` is lowercase, as `names_in` gives it.
        let rows: &[(Namer, &str, &[&str], &str)] = &[
            (file, "a.pdf", &[], "a.pdf"),
            (file, "a.pdf", &["a.pdf"], "a (1).pdf"),
            (file, "a.pdf", &["a.pdf", "a (1).pdf"], "a (2).pdf"),
            (
                file,
                "a.pdf",
                &["a.pdf", "a (1).pdf", "a (3).pdf"],
                "a (2).pdf",
            ),
            (file, "a (2).pdf", &["a (2).pdf"], "a (3).pdf"),
            (file, "a (2).pdf", &["a (2).pdf", "a (3).pdf"], "a (4).pdf"),
            (file, "a (x).pdf", &["a (x).pdf"], "a (x) (1).pdf"),
            (file, "a ().pdf", &["a ().pdf"], "a () (1).pdf"),
            (file, "a (+1).pdf", &["a (+1).pdf"], "a (+1) (1).pdf"),
            (file, "a(2).pdf", &["a(2).pdf"], "a(2) (1).pdf"),
            (
                file,
                "a (99999999999999999999).pdf",
                &["a (99999999999999999999).pdf"],
                "a (99999999999999999999) (1).pdf",
            ),
            (
                file,
                "a (18446744073709551614).pdf",
                &["a (18446744073709551614).pdf"],
                "a (18446744073709551615).pdf",
            ),
            (
                file,
                "a (18446744073709551615).pdf",
                &["a (18446744073709551615).pdf"],
                "a (18446744073709551615) (1).pdf",
            ),
            (file, "notes", &["notes"], "notes (1)"),
            (file, ".env", &[".env"], ".env (1)"),
            (file, "A.PDF", &["a.pdf"], "A (1).PDF"),
            (file, "A.PDF", &["a.pdf", "a (1).pdf"], "A (2).PDF"),
            (folder, "v1.2", &[], "v1.2"),
            (folder, "v1.2", &["v1.2"], "v1.2 (1)"),
            (
                folder,
                "v1.2",
                &["v1.2", "v1.2 (1)", "v1.2 (3)"],
                "v1.2 (2)",
            ),
            (folder, "Photos", &["photos"], "Photos (1)"),
        ];
        for (namer, name, taken, expected) in rows {
            let taken: HashSet<String> = taken.iter().map(|t| t.to_string()).collect();
            assert_eq!(
                namer(name, &taken),
                *expected,
                "{name} with {taken:?} taken"
            );
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// Some already end in a Clash Suffix, at the edges of `u64` too, so
        /// counting on from it is reached.
        fn name() -> impl Strategy<Value = String> {
            let suffix = prop_oneof![0..5u64, Just(u64::MAX - 1), Just(u64::MAX), any::<u64>()];
            prop_oneof![
                "[a-zA-Z .()0-9]{0,12}",
                any::<String>(),
                ("[a-zA-Z ]{0,6}", suffix, "(\\.[a-zA-Z]{0,4})?")
                    .prop_map(|(base, n, ext)| format!("{base} ({n}){ext}")),
            ]
        }

        /// Lowercase, as `names_in` gives them, and mostly the name's own
        /// suffixed forms, so clashes are common.
        fn taken_for(name: String) -> impl Strategy<Value = (String, HashSet<String>)> {
            let (stem, extension) = split_extension(&name);
            let (base, _) = strip_suffix(stem).unwrap_or((stem, 0));
            let mut near: Vec<String> = (0..6)
                .map(|n| format!("{base} ({n}){extension}").to_lowercase())
                .collect();
            near.push(name.to_lowercase());
            (
                proptest::sample::subsequence(near.clone(), 0..=near.len()),
                prop::collection::vec("[a-z .()0-9]{0,10}", 0..4),
            )
                .prop_map(move |(near, other)| {
                    (name.clone(), near.into_iter().chain(other).collect())
                })
        }

        proptest! {
            #[test]
            fn a_clash_suffix_is_never_taken_keeps_the_extension_and_is_the_name_when_free(
                (name, taken) in name().prop_flat_map(taken_for)
            ) {
                let free = free_name(&name, &taken);
                prop_assert!(!taken.contains(&free.to_lowercase()), "{free} is taken");
                prop_assert_eq!(split_extension(&free).1, split_extension(&name).1);
                if !taken.contains(&name.to_lowercase()) {
                    prop_assert_eq!(&free, &name);
                }

                let folder = free_folder_name(&name, &taken);
                prop_assert!(!taken.contains(&folder.to_lowercase()), "{folder} is taken");
                prop_assert!(folder.starts_with(name.as_str()));
            }

            #[test]
            fn splitting_a_name_loses_nothing(
                name in prop_oneof![any::<String>(), "[.a-z ]{0,8}", "\\.?.{0,4}\\..{0,4}(\\..{0,3})?"]
            ) {
                let (stem, extension) = split_extension(&name);
                prop_assert_eq!(format!("{stem}{extension}"), name);
            }
        }
    }
}
