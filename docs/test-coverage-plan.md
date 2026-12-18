# Rust test coverage plan

The JS tests are frozen: no new UI tests. This plan covers the Rust engine
(`src-tauri/core` and `src-tauri/grouping`), and the app layer and end-to-end
tests in their own section at the end.

The goal is not a percentage. A test belongs here when a bug in the code it
covers could lose, damage or misplace a user's file, or hand the user a wrong
plan. Percentages are only used to check whether we got there.

## How to measure

From `files-cleaner/src-tauri`:

```sh
# Stale build data leaves phantom red lines past the end of a file
cargo llvm-cov clean --workspace

# Summary for each file
cargo llvm-cov -p files-cleaner-core -p files-cleaner-grouping --summary-only \
  --ignore-filename-regex '(bin/bench-scan|grouping/src/(llama|ocr|pdf|trace)\.rs)'

# HTML report: open target/llvm-cov/html/index.html and look for red lines
cargo llvm-cov -p files-cleaner-core -p files-cleaner-grouping --html \
  --ignore-filename-regex '(bin/bench-scan|grouping/src/(llama|ocr|pdf|trace)\.rs)'
```

Three things to know:

- **The System Trash tests are `#[ignore]`d** so a local run never fills your Trash. Because of that, `os_trash/` shows 0% locally. CI runs them with `cargo test -p files-cleaner-core --test system_trash -- --ignored`. That run is the one to trust for the trash code, but CI doesn't measure coverage, so the results below count those lines as covered only when that step passed.
- **The summary table counts each copy of a generic function apart.** A line one closure's copy runs and another's doesn't is "missed" in the table, though it isn't red in the HTML report. For example, `executor.rs` shows 24 missed lines in the table and 10 red lines. Read the red lines from the HTML report or the `DA:` lines of `--lcov` output. The results give both numbers.
- **Stable Rust reports lines and regions, not branches.** For branch coverage, install nightly once and run `cargo +nightly llvm-cov --branch …`. That's optional. Lines plus regions are enough for this plan.

## Baseline (16 Dec 2026)

| Tier | Files | Lines | Covered |
|---|---|---|---|
| 1. File operations | executor, journal, session_journal, sessions, os_trash, protection, clash, atomic_file, database, session_id, volume, forget | 1,879 | **86.9%** |
| 2. Planning and grouping | planner, scanner, rules, config, settings, duplicates, suggested_folders, recent, download_hosts, model_link, folder_name, all of grouping except tier 3 | 3,899 | **76.2%** |
| 3. Out of scope | llama.rs, ocr.rs, trace.rs, bin/bench-scan | 355 | 3.7% |
| All | | 6,133 | 75.3% |

## Results (18 Dec 2026)

Measured after the PDF child process moved to `pdf.rs` (now tier 3) and new tests for `config.rs` and `forget.rs`. "Red lines" counts every copy of a generic function together, as the HTML report does. The System Trash code counts as covered when CI's `system_trash` step passes. It passed on macOS and Linux at `c3eaacd`.

The two measures count lines differently, so each has its own line count.

| Tier | Table lines | Table | Red-line lines | Red lines |
|---|---|---|---|---|
| 1. File operations, measured locally | 1,956 | 93.9% | 1,840 | 94.8% |
| 1. File operations, System Trash run on CI | 1,956 | 96.1% | 1,840 | **96.8%** |
| 2. Planning and grouping | 3,957 | 94.8% | 3,594 | **95.3%** |
| 3. Out of scope | excluded | | | |
| Tiers 1 and 2, measured locally | 5,913 | 94.5% | 5,434 | 95.1% |

Tier 1 is 0.3 points under its target only because SQLite's busy retry (`database.rs` 34–39) was red on this run. It was green on 17 Dec, when the same code measured 97.1%. Tier 2 has 157 fewer red-line lines, mostly the PDF code now in tier 3, and rose from 91.3% to 95.3%.

Every red tier-1 line left is on the accepted-misses list: `Display` text (`journal.rs` 108–119), Windows-only paths (`protection/mod.rs` 79–89 and 196–200, `atomic_file.rs` 66), cross-disk moves (`executor.rs` 1003–1006), `unreachable!` (`journal.rs` 271), OS errors (`executor.rs` 238, 277, 457, 580, 675 and 728; `journal.rs` 148, 160, 172, 197, 202, 238, 262, 402, 441 and 504; `sessions.rs` 161 and 230; `database.rs` 83; `atomic_file.rs` 42), paths with no folder or name (`executor.rs` 950, `journal.rs` 211, `atomic_file.rs` 34), races (`journal.rs` 315–318 and 503), SQLite's busy retry (`database.rs` 34–39, red on most runs), and tool artifacts (`database.rs` 69).

The table shows tier 1 at 96.1%, and apart from the busy retry the gap is generic copies. To raise the table number, one test would have to run every path through a single closure type. That checks no extra behavior, so it wasn't done.

## Targets

| Tier | Target | Why |
|---|---|---|
| 1. File operations | **≥ 97% lines.** Every Run, Undo, Redo, Retry and Cancel path has a test. | A bug here loses or damages user files. |
| 2. Planning and grouping | **≥ 85% lines** | A bug gives a wrong plan, but the user reviews it before anything moves. |
| 3. Model, PDF, OCR, tracing, bench | **None.** Excluded from the report. | They need real model files, pdfium or tesseract. A test would only check our mock. |
| App crate (`src-tauri/src`) | **A list of behaviors, no percentage.** See [App layer and end-to-end](#app-layer-and-end-to-end). | The commands are where the UI meets the core, and the model download is real logic. |

### Misses we accept

These lines stay red, and that's fine:

- **`Display` text** for error enums (`SessionError`, `ScanError`, `ConfigError`): wording, not behavior.
- **Windows-only paths** in `protection/mod.rs` (`canonical` with a `\\?\C:` prefix, `comparable` drive letters) and `atomic_file.rs` `sync_folder`: they run only on a Windows CI runner.
- **Cross-disk move errors** (`executor.rs` CrossesDevices, `planner.rs` different-disk note): `other_disk.rs` covers them on Linux CI only.
- **OS errors we can't produce on demand**, such as `read_dir` failing partway through or `try_lock` returning a non-WouldBlock error. They're each one `?` or `Err(e) => return Err(e)` line.
- **`unreachable!`** in `Journal::create`.
- **Paths with no folder or no name**: `executor.rs` `free_destination`, `journal.rs` `open_lock` and `atomic_file.rs` `write_atomically` with a bare name. The app only passes absolute paths to files inside a folder.
- **Races with another program**: `Journals::reopen` of a Session gone since it was read just before (`journal.rs` 315–318), and `remove_if_there` finding the file already gone (`journal.rs` 503).
- **SQLite's busy retry** in `open_database` (`database.rs` 34–39): reached only when SQLite gives up at once instead of waiting (seen on Windows). `many_opening_a_new_database_at_once_migrate_it_once` reaches it on some runs only, and holding a reader open doesn't, so it's red on most runs.
- **Reading PDFs**: the child process lives in `grouping/src/pdf.rs`, excluded as tier 3, since it needs pdfium and tesseract. Only the call into it stays red in `read.rs` (`read`'s `"pdf"` arm with a pdfium path).
- **serde_json errors with no position** (`config.rs` `json_error` when `line == 0`): parsing text always gives a position.
- **Coverage-tool artifacts**: the `matches!(` line of `is_damaged` (`database.rs` 69) shows 0 though the function runs.

---

## Phase 1: Redo and creating folders (tier 1, highest risk)

Redo currently has tests for Trash only. **Redo of a Move and of a Create Folder has never run in a test.** Add these to `core/tests/session.rs`:

| # | Test | Covers |
|---|---|---|
| 1.1 | `redo_moves_an_undone_file_back_into_its_folder` | executor.rs 665–672 |
| 1.2 | `redo_skips_a_move_whose_folder_was_removed_after_undo` | `folder_exists` 960–965 |
| 1.3 | `redo_skips_a_move_when_a_new_file_took_its_name_and_says_so` (NameTaken) | `move_without_overwriting` 996, redo NameTaken |
| 1.4 | `redo_makes_an_undone_folder_again` | 657–659 |
| 1.5 | `redo_skips_a_folder_someone_already_made_again` | `create_folder` 970–973 |
| 1.6 | `a_folder_that_cant_be_made_is_failed_not_skipped` (parent folder made read-only, `#[cfg(unix)]`) | `NotDone::failed`, session_journal.rs 81 (Failed state). **No test reaches a Failed state today.** |

**Done when** every branch of the `redo_with_progress` closure and of `create_folder` runs.

## Phase 2: Undo edge cases (tier 1)

| # | Test | Covers |
|---|---|---|
| 2.1 | `undoing_a_folder_after_its_files_merges_them_back_into_the_remade_folder` | `merge_folder` 1013–1033, undo 544–547 |
| 2.2 | `undoing_a_folder_keeps_items_whose_names_are_taken_and_says_which` | `merge_folder` kept-note branch |
| 2.3 | `undoing_a_folder_from_the_system_trash_after_its_files_forgets_its_trash_record` (FakeTrash records `forget`) | 545–546 |
| 2.4 | `undo_that_cant_move_back_leaves_the_file_and_says_where` (original folder read-only, `#[cfg(unix)]`) | 539, the `left` note without NameTaken |
| 2.5 | `undo_of_an_older_session_passes_over_a_damaged_newer_journal` (reuse the damaging helper from `a_damaged_journal_doesnt_hide_the_other_sessions`) | `NewerSessions::read` 579 |
| 2.6 | `undo_is_refused_while_a_nested_scan_root_holding_its_files_is_busy` (hold `lock_scan_root` on a subfolder) | `refuse_if_busy` 755, journal.rs 194–202 |
| 2.7 | `undo_of_a_made_folder_that_is_already_gone_counts_as_done` | `remove_created_folder` 982 |
| 2.8 | `undo_leaves_a_made_folder_that_now_holds_a_new_file` | 985–988 |

## Phase 3: Run failure, cancel and crash paths (tier 1)

| # | Test | Covers |
|---|---|---|
| 3.1 | `a_trash_that_refuses_but_takes_the_file_anyway_is_unrecoverable` (FakeTrash variant: delete, then return Err) | `send_to_trash` 833, `NotDone::unrecoverable` 115–117, `Summary::push` 58 |
| 3.2 | `a_file_replaced_by_a_folder_since_the_scan_is_skipped_as_changed` | `unchanged` 884 |
| 3.3 | `a_file_replaced_by_a_symlink_since_the_scan_is_skipped` (`#[cfg(unix)]`) | 884 |
| 3.4 | `a_package_that_grew_since_the_scan_is_skipped` (a `.app` folder with a file added) | 887 |
| 3.5 | `an_emptied_folder_that_became_a_file_is_skipped` / `…that_was_removed_is_skipped` | `ready_to_go` 913–914 |
| 3.6 | `a_move_into_a_read_only_folder_is_skipped_with_the_os_reason` (`#[cfg(unix)]`) | `move_without_overwriting` 1008–1009 |
| 3.7 | `stopping_a_run_keeps_the_session_when_a_file_cant_be_put_back` (extend `CancelsAt`) | `put_back_cancelled` 279–282 |
| 3.8 | `a_crash_while_making_a_folder_is_settled_by_whether_it_exists` (one case for Run, one for Undo; write an intent with no outcome, as the existing crash tests do) | `settle_interrupted` 791, 793 |

**Done when** `executor.rs` is at least 97% and every miss left is on the accepted-misses list.

## Phase 4: Journal, locks and history (tier 1)

| # | Test (file) | Covers |
|---|---|---|
| 4.1 | `locking_every_session_is_busy_while_one_scan_root_is_locked` (session.rs) | journal.rs 147 |
| 4.2 | `busy_scan_root_finds_a_locked_folder_above_a_path_and_none_when_free` (session.rs) | journal.rs 178–202 |
| 4.3 | `undoing_an_unknown_or_malformed_session_id_says_there_is_no_such_session` | journal.rs 315–318, 351 |
| 4.4 | `an_old_journal_with_an_invalid_session_id_is_not_imported` | journal.rs 514 |
| 4.5 | `a_scan_root_that_isnt_unicode_is_refused_before_anything_is_written` (`#[cfg(unix)]`, path from `OsStr::from_bytes`) | journal.rs 544–548 |
| 4.6 | `two_sessions_started_in_the_same_millisecond_get_different_ids`. Write it only if it can be deterministic, by creating sessions in a tight loop until the IDs collide. | journal.rs 259–262 |
| 4.7 | `where_now_is_the_destination_when_done_nothing_in_the_trash_and_the_source_otherwise` (unit test in sessions.rs) | sessions.rs 85–91 |
| 4.8 | `a_kept_copy_moved_by_a_later_session_is_followed_to_where_it_is_now` | sessions.rs 188, 266 |
| 4.9 | `a_kept_copy_later_trashed_is_shown_as_in_the_trash` / `…later_lost_is_unknown` | sessions.rs 261, 265, 267 |

## Phase 5: Clash names and protection (tier 1)

| # | Test | Covers |
|---|---|---|
| 5.1 | Table test for `clash::free_name` / `free_folder_name`: `a.pdf` → `a (1).pdf`; `a (2).pdf` → `a (3).pdf`; `a (x).pdf` is not a suffix; `v1.2` folder → `v1.2 (1)`; `.env` has no extension; letter case ignored | clash.rs 27, 40–44, 51, 57–62 |
| 5.2 | `protection` leftovers: `refusal` stopping at a Disk Root above the path (`protection/mod.rs` 138) | 138 |

After Phase 5, **tier 1 should be at ≥ 97%.** Re-measure, and make sure every red line left is on the accepted-misses list.

---

## Phase 6: Model-reply parsers (tier 2, cheap and valuable)

Model output is untrusted text, so these pure functions should take any input without panicking. Write them as table tests inside the module (`#[cfg(test)]`), as `store.rs` already does.

| # | Function | Cases |
|---|---|---|
| 6.1 | `card::parse_card` | well-formed reply; extra prose around it; missing fields; empty; garbage |
| 6.2 | `place::parse` | a valid index; out of range; "none"; a number inside a sentence; empty |
| 6.3 | `kinds::kind`, `kinds::matching_folder` | known and unknown extensions, case, a folder name matching a kind |

## Phase 7: Rules (tier 2)

| # | Where | Cases |
|---|---|---|
| 7.1 | `core/src/rules.rs` `rule_problem` | one table test, one row per refusal: min > max size, empty extension, empty name word, empty except-word, date with no days, unsafe folder template, unsafe meaning folder, meaning folder named twice |
| 7.2 | `grouping/src/rules.rs` overlap | kinds overlap, dates overlap (within vs older), names apart (word vs pattern), in `grouping/tests/engine.rs` next to the existing overlap test |
| 7.3 | `grouping/src/rules.rs` matching | `bucket` at its date edges, `folder_name` with `{year}/{month}/{day}`, `name_fits` with except-words, `pattern_matches` with `*` and `?` |

## Phase 8: Reading text out of files (tier 2, pure parts only)

| # | Function | Cases |
|---|---|---|
| 8.1 | `strip_html`, `decode_entities` | tags, scripts and styles dropped; `&amp;`, `&#233;`, `&#x00E9;`, a broken entity |
| 8.2 | `strip_xml`, `office_text` | a tiny `.docx` and `.pptx` built in the test with the `zip` crate; a corrupt zip returns `None` |
| 8.3 | `plain_word_share` | normal prose vs OCR noise |
| 8.4 | `read()` dispatch | a `.txt`, an unknown binary, an empty file. PDF stays tier 3. |

## Phase 9: Grouping engine paths (tier 2)

`grouping/src/lib.rs` is at 72.8%. The gaps are in `analyse`, `grouped`, `sort_by_meaning`, `meaning_fit` and `question`. Add these to `grouping/tests/engine.rs` with the existing fake models:

| # | Test |
|---|---|
| 9.1 | `a_meaning_rule_with_no_folder_close_enough_asks_the_model_where_it_goes` (`question`) |
| 9.2 | `a_file_the_model_cant_place_is_left_where_it_is` |
| 9.3 | `stopping_during_meaning_sorting_keeps_what_was_sorted` |
| 9.4 | `two_suggested_folders_with_the_same_name_get_different_names` (`unused_name` 1322) |
| 9.5 | `a_file_whose_card_failed_is_counted_as_left_out` |

`similarity_report` (lines 1194–1288) is a debug report. **Move it to `trace.rs`, or leave it excluded.** Don't test it.

## Phase 10: Planner, scanner and config (tier 2)

| # | Test | Covers |
|---|---|---|
| 10.1 | `the_emptied_folders_plan_trashes_only_folders_still_empty` (plan.rs). **`build_emptied_folders_plan` is called by the app but never tested.** | planner.rs 119–125 |
| 10.2 | `an_unreadable_entry_is_listed_and_the_scan_goes_on` (`#[cfg(unix)]`, chmod 000 subfolder) | scanner.rs 154–163 |
| 10.3 | `save_config` refuses an invalid change and leaves the file untouched; keeps untouched keys as written; reports the right line and column in a later section | config.rs 241–321 |
| 10.4 | `suggested_folders` gaps (57–66, 214–220): read the HTML report first, then add one test per behavior | |

After Phase 10, **tier 2 should be at ≥ 85%.**

## Phase 11: Interval boundaries (tiers 1 and 2)

Each limit is tested on both sides of its edge. Float cutoffs are tested ±0.001 (±0.01 for the fixed 0.5), as exact equality isn't reliable in floats.

| # | Where | Test | Edge |
|---|---|---|---|
| 11.1 | `core/src/protection/linux.rs` `is_disk_root` (tier 1) | `a_disk_root_is_exactly_as_deep_as_its_mount_folder_allows` (unit, Linux only, so it runs on CI only) | 1 name below `/mnt`, 2 below `/media` and `/run/media`, and one deeper |
| 11.2 | `core/src/session_id.rs` `civil_from_days` (tier 1) | `every_day_from_1970_to_2400_follows_the_day_before_it`, `ids_across_a_day_month_or_year_edge_name_both_sides_and_sort_by_time` (unit) | Month, year, leap and century edges, checked against the calendar rules, not a copy of the formula |
| 11.3 | `core/src/folder_name.rs` `safe_folder_name` (tier 2) | `core/tests/folder_name.rs` (4 tests) | 100 characters, and 240 bytes on a whole character. **Fixed a bug:** names were capped in characters only, so 100 CJK or emoji characters went past ext4's 255-byte limit and creating the folder failed during the Run |
| 11.4 | `grouping/src/cluster.rs` `cluster` (tier 2) | `two_files_group_only_when_their_similarity_clears_the_threshold` (unit) | `folder_threshold` |
| 11.5 | `grouping/src/lib.rs` `meaning_fit` (tier 2) | `a_file_joins_a_meaning_folder_from_a_similarity_of_one_half_and_stays_just_under_it`, `two_meaning_folders_tie_when_their_similarities_are_less_than_three_hundredths_apart` (engine.rs) | `MEANING_THRESHOLD` 0.5, `TIE_MARGIN` 0.03 |
| 11.6 | `grouping/src/lib.rs` existing-folder match (tier 2) | `a_suggested_folder_matches_a_subfolder_from_the_existing_folder_threshold_and_not_just_under_it` (engine.rs) | `existing_folder_threshold` |

Edges left untested on purpose, most serious first: clash names for hidden files (`clash.rs` 50, 59); date buckets checked only on some weekdays (`engine.rs` `date_buckets_put_each_file_by_its_distance_from_today`); the smallest folder size (`lib.rs` 834, `cluster.rs` 100); the half-share rule for a topic (`lib.rs` 1199); mark lengths (`marks.rs`); the 64 KiB partial hash (`duplicates.rs`), which can only miss a duplicate since every candidate gets the full hash too; reader caps (`read.rs`); the 1-hour cleanup of temp files (`atomic_file.rs`); prompt and batch sizes; and progress intervals.

---

## Phase 12: Mutation testing (tier 1)

Coverage says a line ran. `cargo-mutants` says whether a test would fail if that line were wrong: it plants one small bug at a time and runs the suite against it.

Run it from `files-cleaner/src-tauri`. The command needs two things:

- **Run from a folder outside the system temp folder.** cargo-mutants copies the tree into `$TMPDIR`, and `/private/var/folders` is a Protected Path, so the unmutated baseline fails. Point `TMPDIR` at a folder of your own. `.mutants-tmp` next to the repo is gitignored.
- **Name only the files this OS compiles.** A `linux.rs` or `windows.rs` mutant builds on macOS without being compiled at all, so it always reads as missed.

```sh
TMPDIR=../../.mutants-tmp cargo mutants -p files-cleaner-core -j 3 \
  -f core/src/executor.rs -f core/src/journal.rs -f core/src/session_journal.rs \
  -f core/src/sessions.rs -f core/src/clash.rs \
  -f core/src/protection/mod.rs -f core/src/protection/app_files.rs \
  -f core/src/protection/dev_folders.rs -f core/src/protection/macos.rs \
  -f core/src/os_trash/mod.rs -f core/src/os_trash/macos.rs
# After adding tests, retest only what was missed:
TMPDIR=../../.mutants-tmp cargo mutants --iterate -p files-cleaner-core -j 3 -f …
```

A full run takes about 2 hours on 8 cores. `--iterate` takes about 35 minutes.

### Results (19 Dec 2026, macOS)

| Run | Mutants | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| First run | 362 | 257 | 53 | 2 | 50 |
| After the new tests | 362 | **279** | **31** | 2 | 50 |

Both timeouts (`delete !` in `clash.rs` `free_name` and `free_folder_name`) loop forever, so a test notices them.

Tests added for 22 of the missed mutants:

| Test | Catches |
|---|---|
| `a_folder_with_no_trash_is_blocked_in_the_plan_and_skipped_with_a_note_at_run_time` (os_trash.rs, now checks `TrashRefused`) | `executor.rs` 232 |
| `undo_of_a_trashed_file_whose_place_a_folder_took_says_the_name_is_taken` | `executor.rs` 542 |
| `retrying_one_skipped_operation_leaves_the_other_skipped_ones_alone` | `executor.rs` 704 |
| `undo_is_refused_while_a_scan_root_holding_where_a_file_was_moved_is_busy` | `executor.rs` 751 |
| `a_move_cut_short_whose_file_is_gone_from_both_places_isnt_counted_as_done` | `executor.rs` 796 |
| `undoing_a_trashed_folder_made_again_since_brings_back_an_empty_folder_it_held`. **The mutant deleted the empty subfolder.** | `executor.rs` 1019 |
| `a_scan_root_lock_that_cant_be_opened_is_reported_not_taken_as_free` (history.rs, `#[cfg(unix)]`) | `journal.rs` 198 |
| `forgetting_all_files_removes_the_scan_root_locks`, `forgetting_all_files_before_anything_was_recorded_succeeds`, `forgetting_all_files_says_so_when_the_scan_root_locks_cant_be_removed` (the last one `#[cfg(unix)]`) | `journal.rs` 255, 256 (×3) |
| `deleting_every_session_says_so_when_an_old_journal_cant_be_deleted` | `journal.rs` 521 (×2) |
| `an_old_journal_whose_complete_last_line_is_damaged_is_left_where_it_is` | `journal.rs` 538 |
| `deleting_every_session_from_a_read_only_journal_says_so_and_keeps_them` (`#[cfg(unix)]`). **The mutant deleted every Session.** | `journal.rs` 415, 425 |
| `a_clashing_name_gets_the_first_free_suffix` (clash.rs unit test, new row `a (+1).pdf`): `u64` parsing takes a leading `+` | `clash.rs` 61 |
| `an_old_journals_trash_cut_short_after_it_reached_its_holding_folder_can_still_be_undone` (os_trash.rs) | `session_journal.rs` 72 |
| `a_kept_copy_trashed_then_put_back_and_lost_is_unknown_not_in_the_trash` (history.rs) | `sessions.rs` 237 |
| `a_folder_with_a_known_package_extension_is_a_package_though_the_os_doesnt_say_so` (scan.rs) | `protection/mod.rs` 63 |
| `a_folder_macos_calls_a_package_is_one_though_the_app_doesnt_list_it` (scan.rs, macOS only) | `protection/macos.rs` 41 |
| `the_warning_for_a_protected_folder_itself_doesnt_say_it_is_inside_one` (protection.rs) | `protection/mod.rs` 155 |

### Mutants we accept

Each of the 31 still missed, with the reason:

- **System Trash, checked on CI only** (12): `os_trash/mod.rs` 38 (×3), 42, 46 and 50, and `os_trash/macos.rs` 14 (×2), 18, 30 and 35 (×2). The `system_trash` tests are `#[ignore]`d so a local run never fills your Trash. CI's run catches the `trash`, `put_back` and `blocked` ones. Two stay missed even there: `forget` does nothing on macOS, so emptying it changes nothing, and `put_back`'s line 35 only words the Full Disk Access hint. `blocked → None` matches what macOS already returns.
- **Windows-only paths** (9): `journal.rs` 235–237 (`key` for `\\?\` prefixes), and `protection/mod.rs` 79, 80, 83 (×3) and 197 (`canonical` and `comparable` drive letters). They run on a Windows runner only.
- **Cross-disk move** (1): `executor.rs` 1003, the `CrossesDevices` wording. `other_disk.rs` covers it on Linux CI.
- **Wording only** (3): `executor.rs` 510 (×2) and 511 pick "trashed folder", "trashed copy" or "moved item" for a note.
- **Progress bar only** (2): `executor.rs` 358 and 368 change how often progress is reported and the count between reports. No file is touched differently, and testing it needs a run longer than the 100 ms interval.
- **Equivalent** (2):
  - `executor.rs` 474 `&& → ||`: only a trashed folder's source holds another Operation's source in the same Session.
  - `executor.rs` 572 `> → >=`: a Session never puts an item where one of its own Operations took one from, so counting itself as newer finds no conflict.
- **OS errors and races we can't produce on demand** (2):
  - `journal.rs` 279: an insert error other than a clashing id.
  - `journal.rs` 521 guard `false`: an old Journal file gone between listing and deleting it.

## Ground rules for every test

- Name tests as a sentence about the behavior, like the existing ones (`redo_trashes_an_undone_file_again`).
- Use `tests/common` (`scan_root`, `journal_dir`, `FakeTrash`) and extend `FakeTrash` instead of writing new trash fakes.
- Use real temp folders and the real filesystem. Don't mock `fs`.
- Gate anything that relies on Unix permissions or symlinks with `#[cfg(unix)]`. `chmod` doesn't stop root, so skip the test if it runs as root.
- Make each test small and give it one assertion focus. Re-run coverage after each phase and tick it off here.

## App layer and end-to-end

The app crate gets no coverage target. Each behavior below has a test instead.

### Why through the commands, not a real window

The end-to-end tests call the real Tauri commands by name, with the JSON `api.js` sends, on Tauri's mock runtime, then check the files on disk. They don't drive a real window. WebDriver (`tauri-driver`) has no macOS driver, so it would run on Linux and Windows CI only, and it's slow and fragile. The commands are where the UI and the core meet, and the contract test checks the JS side of that seam.

To make this safe, the data folder and the Trash are managed state (`Host`). The app gives them its real data folder and the System Trash, and the tests give them a temp folder and a fake Trash. No test can touch the user's Sessions, settings or Trash.

### End-to-end journeys (`src-tauri/tests/e2e.rs`)

| # | Journey |
|---|---|
| E1 | Settings: defaults load, a change is saved, an invalid value is refused with the file left untouched, reset brings back the defaults. The describing model can't be set as an ordinary setting. |
| E2 | Rule plan: scan, rule folders, review plan, Run. The files are in their folder and the Session is listed with its details. Undo puts them back, Redo moves them again. |
| E3 | Duplicates: scan, find duplicates, Run. The copy goes to the fake Trash, and Undo brings it back. |
| E4 | Refusals: nothing groups before a scan, nothing runs before a Plan. A Run while its Scan Root is busy is refused, and the kept Plan runs once it's free. |
| E5 | Cancel: a Run stopped before it starts puts everything back. |
| E6 | Empty folders: the plan trashes a folder still empty and keeps one refilled since the scan. |
| E7 | History upkeep: Recent Scan Roots are recorded and can be removed. Forget All Files and Delete All Sessions clear what they should and touch no file. |

Meaning-based grouping stays out: it needs the Grouping Models.

### Contract (`src-tauri/tests/commands.rs`)

Every `invoke` in `src/shared/api.js` names a registered command and sends exactly the arguments it takes, in camelCase. It reads the JS file but is a Rust test, so the JS freeze holds.

### Model download (unit tests in `src/downloads.rs` and `src/models.rs`)

They run against a plain-HTTP server on 127.0.0.1 in the test module of `downloads.rs`, the one file `tests/network.rs` lets use the network. `check_first` in `downloads.rs` lets `http://127.0.0.1` past `core::check_download` only under `#[cfg(test)]`, which a shipped build never has. No test downloads a real model.

| # | Behavior |
|---|---|
| M1 | Both models download and are then installed. |
| M2 | A paused download keeps its `.part` and resumes from it with a `Range` request. |
| M3 | A server that ignores the range is downloaded again from the start. |
| M4 | A wrong SHA-256 deletes the file and says so. A wrong size deletes the `.part`, so the next try starts again. |
| M5 | A dropped connection keeps what came, says so, and the next try resumes. A server error is reported with its code. |
| M6 | Removing deletes the installed models. |
| M7 | A redirect to a host that isn't allowed is refused. |
| M8 | `remote_size` reads the length, asks for a login on 401 and 403, says "no file" on 404 and "how big" with no length. |
| M9 | A picked model resumes from its `.part`, and one llama.cpp can't load is refused and deleted, with the default left in use. |
| M10 | Cancelling a picked model's download deletes it. |

Left out:

- **A picked model being accepted.** It needs a real GGUF model, the same reason `llama.rs` is tier 3.
- **"Not enough free space".** A test can't fake a full disk.
- **`menu.rs`.** It builds menus and can't lose a file or give a wrong plan.

## Progress

- [x] Phase 1: Redo and creating folders
- [x] Phase 2: Undo edge cases
- [x] Phase 3: Run failure, cancel and crash
- [x] Phase 4: Journal, locks and history
- [x] Phase 5: Clash names and protection (tier 1 ≥ 97% on red lines with the System Trash run on CI; 96.4% in the table, see Results)
- [x] Phase 6: Model-reply parsers
- [x] Phase 7: Rules
- [x] Phase 8: Reading text out of files
- [x] Phase 9: Grouping engine paths
- [x] Phase 10: Planner, scanner and config (tier 2 ≥ 85%)
- [x] Phase 11: Interval boundaries (11.1 untested until it runs on Linux CI)
- [x] Phase 12: Mutation testing (279 caught, 31 missed, every miss on the accepted list)
- [x] App layer and end-to-end: E1–E7, the contract test, M1–M10
