//! The UI calls commands by name, with arguments named in camelCase. A command
//! or argument renamed on one side only fails at runtime, so this compares
//! `src/shared/api.js` with the commands the app registers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

type Commands = BTreeMap<String, BTreeSet<String>>;

/// Splits on `separator` outside any brackets.
fn split_top(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            c if c == separator && depth == 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

/// The text inside the bracket that opens at `text[0]`.
fn inside(text: &str, open: char, close: char) -> &str {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return &text[1..at];
            }
        }
    }
    panic!("no closing {close} in {text}");
}

fn ui_commands(api: &str) -> Commands {
    let mut found = Commands::new();
    for (at, _) in api.match_indices("invoke(\"") {
        let rest = &api[at + "invoke(\"".len()..];
        let name_end = rest.find('"').unwrap();
        let after = rest[name_end + 1..].trim_start();
        let keys = match after.strip_prefix(',') {
            Some(args) => split_top(inside(args.trim_start(), '{', '}'), ',')
                .into_iter()
                .map(|entry| entry.split(':').next().unwrap().trim().to_string())
                .collect(),
            None => BTreeSet::new(),
        };
        // Every call's keys count, so one call site with a typo can't hide.
        found
            .entry(rest[..name_end].to_string())
            .or_default()
            .extend(keys);
    }
    found
}

fn camel_case(name: &str) -> String {
    let mut words = name.split('_');
    let mut camel = words.next().unwrap().to_string();
    for word in words {
        let mut letters = word.chars();
        if let Some(first) = letters.next() {
            camel.extend(first.to_uppercase());
            camel.push_str(letters.as_str());
        }
    }
    camel
}

/// Tauri fills these itself; the UI never sends them.
fn from_tauri(param_type: &str) -> bool {
    ["State<", "tauri::State<", "AppHandle", "Window", "Webview"]
        .iter()
        .any(|kind| param_type.starts_with(kind))
}

/// The command's own signature, not a helper of the same name.
fn command_args(sources: &str, name: &str) -> BTreeSet<String> {
    let rest = sources
        .match_indices("#[tauri::command]")
        .map(|(at, _)| &sources[at..])
        .map(|text| &text[text.find("fn ").unwrap() + "fn ".len()..])
        .find(|text| text.starts_with(&format!("{name}(")) || text.starts_with(&format!("{name}<")))
        .unwrap_or_else(|| panic!("no command {name}"));
    let params = inside(&rest[rest.find('(').unwrap()..], '(', ')');
    split_top(params, ',')
        .into_iter()
        .filter_map(|param| {
            let (arg, param_type) = param.split_once(':').unwrap();
            (!from_tauri(param_type.trim())).then(|| camel_case(arg.trim()))
        })
        .collect()
}

fn registered_commands(lib: &str, sources: &str) -> Commands {
    let start = lib.find("generate_handler!").unwrap();
    let list = inside(&lib[start + lib[start..].find('[').unwrap()..], '[', ']');
    split_top(list, ',')
        .into_iter()
        .map(|path| path.rsplit("::").next().unwrap().to_string())
        .map(|name| {
            let args = command_args(sources, &name);
            (name, args)
        })
        .collect()
}

#[test]
fn every_command_the_ui_calls_is_registered_with_the_arguments_it_sends() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let api = fs::read_to_string(app.join("../src/shared/api.js")).unwrap();
    let lib = fs::read_to_string(app.join("src/lib.rs")).unwrap();
    let menu = fs::read_to_string(app.join("src/menu.rs")).unwrap();

    let ui = ui_commands(&api);
    let registered = registered_commands(&lib, &format!("{lib}\n{menu}"));

    assert!(ui.len() > 40, "api.js was read: {} commands", ui.len());
    let names: BTreeSet<&String> = ui.keys().chain(registered.keys()).collect();
    let mismatched: Vec<String> = names
        .into_iter()
        .filter(|name| ui.get(*name) != registered.get(*name))
        .map(|name| {
            format!(
                "{name}: api.js sends {:?}, Rust takes {:?}",
                ui.get(name),
                registered.get(name)
            )
        })
        .collect();
    assert!(mismatched.is_empty(), "{mismatched:#?}");
}
