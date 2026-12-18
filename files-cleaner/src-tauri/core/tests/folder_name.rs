use files_cleaner_core::safe_folder_name;

#[test]
fn a_name_of_100_characters_is_kept_and_a_longer_one_is_cut_to_100() {
    let hundred = "a".repeat(100);

    assert_eq!(safe_folder_name(&hundred), Some(hundred.clone()));
    assert_eq!(safe_folder_name(&"a".repeat(101)), Some(hundred));
}

#[test]
fn a_cut_that_ends_on_a_space_or_dot_drops_it() {
    let name = format!("{} . tail", "a".repeat(98));

    assert_eq!(safe_folder_name(&name), Some("a".repeat(98)));
}

/// "ệ" (U+1EC7) is 3 bytes, so 80 of them are 240 bytes.
#[test]
fn a_name_in_multibyte_characters_is_cut_to_240_bytes_on_a_whole_character() {
    let eighty = "\u{1EC7}".repeat(80);

    assert_eq!(safe_folder_name(&eighty), Some(eighty.clone()));
    assert_eq!(
        safe_folder_name(&"\u{1EC7}".repeat(81)),
        Some(eighty.clone())
    );
    assert_eq!(
        safe_folder_name(&format!("{}a", "\u{1EC7}".repeat(80))),
        Some(eighty)
    );
}

#[test]
fn a_cut_name_with_a_clash_suffix_still_fits_in_255_bytes() {
    let longest = safe_folder_name(&"😀".repeat(100)).unwrap();

    assert_eq!(longest.chars().count(), 60);
    assert!(format!("{longest} (999)").len() <= 255);
}
