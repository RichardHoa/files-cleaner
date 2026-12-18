//! Files are only ever opened for reading.

use std::io::Read;
use std::path::Path;

use crate::pdf;

#[derive(Debug, Clone)]
pub struct Content {
    pub name: String,
    pub file_name: String,
    pub body: String,
    /// No text layer, and OCR couldn't read it either.
    pub scanned: bool,
}

/// Raise it when a file would be read differently, so cards from the old
/// reading aren't used.
pub const READER_VERSION: u32 = 4;

pub(crate) const MAX_CHARS: usize = 2000;

const PLAIN_TEXT: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "xml", "log", "yaml", "yml", "toml", "ini",
    "tex", "rst", "org", "srt", "vtt", "rs", "py", "js", "mjs", "ts", "jsx", "tsx", "java", "kt",
    "swift", "c", "h", "cc", "cpp", "hpp", "cs", "go", "rb", "php", "sh", "zsh", "bash", "ps1",
    "sql", "css", "scss", "r", "m", "lua", "dart", "scala", "svelte", "vue", "ipynb",
];

/// So a zip bomb can't exhaust memory.
const MAX_XML_BYTES: u64 = 4 * 1024 * 1024;

/// Larger than for other text: it can come after long style and script blocks.
const MAX_HTML_BYTES: u64 = 1024 * 1024;

const HTML_HIDDEN: &[&str] = &[
    "script", "style", "template", "svg", "math", "noscript", "iframe", "object", "canvas",
];

const HTML_BLOCKS: &[&str] = &[
    "title",
    "p",
    "br",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "tr",
    "td",
    "th",
    "dt",
    "dd",
    "pre",
    "blockquote",
    "table",
    "ul",
    "ol",
    "hr",
    "figcaption",
];

pub fn read(path: &Path, name: &str, pdfium: Option<&Path>, tessdata: Option<&Path>) -> Content {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    let (body, scanned) = match ext.as_str() {
        "pdf" => pdfium.map_or((String::new(), false), |pdfium| {
            pdf::read(pdfium, path, tessdata)
        }),
        "docx" | "pptx" | "xlsx" => (prose(office_text(path, &ext)), false),
        "html" | "htm" => (prose(html_text(path)), false),
        _ if PLAIN_TEXT.contains(&ext.as_str()) => (prose(plain_text(path)), false),
        _ => (String::new(), false),
    };
    Content {
        name: name_words(name),
        file_name: name.to_string(),
        body,
        scanned,
    }
}

/// Empty when too little of it is words to be worth reading.
pub(crate) fn prose(text: Option<String>) -> String {
    text.map(|text| truncate(&collapse_whitespace(&text), MAX_CHARS))
        .filter(|body| body.chars().filter(|c| c.is_alphabetic()).count() >= 20)
        .unwrap_or_default()
}

/// Dates and amounts count as plain, so `.,:/-` is allowed between digits.
pub(crate) fn plain_word_share(text: &str) -> f32 {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain = words
        .iter()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| {
            !w.is_empty()
                && (w.chars().all(char::is_alphabetic)
                    || w.chars().all(|c| c.is_ascii_digit() || ".,:/-".contains(c)))
        })
        .count();
    plain as f32 / words.len().max(1) as f32
}

pub fn name_words(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let mut out = String::with_capacity(stem.len() + 8);
    let mut prev: Option<char> = None;
    for c in stem.chars() {
        if c.is_alphanumeric() {
            if let Some(p) = prev {
                let camel = p.is_lowercase() && c.is_uppercase();
                let digit_edge =
                    p.is_alphabetic() != c.is_alphabetic() && (p.is_numeric() || c.is_numeric());
                if (camel || digit_edge) && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        prev = Some(c);
    }
    out.trim_end().to_string()
}

fn collapse_whitespace(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((i, _)) => text[..i].to_string(),
        None => text.to_string(),
    }
}

fn plain_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_CHARS as u64 * 4)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn office_text(path: &Path, ext: &str) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut parts: Vec<String> = match ext {
        "docx" => vec!["word/document.xml".into()],
        "xlsx" => vec!["xl/sharedStrings.xml".into()],
        _ => archive
            .file_names()
            .filter_map(Result::ok)
            .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
            .map(|n| n.into_owned())
            .collect(),
    };
    // slide2 before slide10
    parts.sort_by_key(|n| {
        n.trim_start_matches(|c: char| !c.is_ascii_digit())
            .trim_end_matches(".xml")
            .parse::<u32>()
            .unwrap_or(0)
    });
    let mut text = String::new();
    for part in parts {
        let Ok(entry) = archive.by_name(&part) else {
            continue;
        };
        let mut xml = String::new();
        if entry.take(MAX_XML_BYTES).read_to_string(&mut xml).is_err() {
            continue;
        }
        strip_xml(&xml, &mut text);
        if text.chars().count() >= MAX_CHARS {
            break;
        }
        text.push(' ');
    }
    Some(text)
}

/// Word splits words across runs, so runs inside one paragraph join directly.
fn strip_xml(xml: &str, out: &mut String) {
    let mut rest = xml;
    let mut chars = out.chars().count();
    while let Some(lt) = rest.find('<') {
        let text = decode_entities(&rest[..lt]);
        chars += text.chars().count();
        out.push_str(&text);
        if chars >= MAX_CHARS {
            return;
        }
        let Some(gt) = rest[lt..].find('>') else {
            return;
        };
        let tag = &rest[lt + 1..lt + gt];
        let local = tag
            .trim_start_matches('/')
            .split([' ', '/'])
            .next()
            .unwrap_or("");
        let local = local.rsplit(':').next().unwrap_or(local);
        if matches!(local, "p" | "br" | "tab" | "si" | "c" | "tc" | "cr") && !out.ends_with(' ') {
            out.push(' ');
            chars += 1;
        }
        rest = &rest[lt + gt + 1..];
    }
}

fn html_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_HTML_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(strip_html(&String::from_utf8_lossy(&bytes)))
}

/// The models must never see styles, scripts or markup.
fn strip_html(html: &str) -> String {
    // ASCII lowercasing keeps every byte where it was, so offsets found in
    // `lower` index `html` too.
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut chars = 0;
    let mut at = 0;
    while let Some(lt) = lower[at..].find('<').map(|i| at + i) {
        let text = decode_entities(&html[at..lt]);
        chars += text.chars().count();
        out.push_str(&text);
        if chars >= MAX_CHARS {
            return out;
        }
        if lower[lt..].starts_with("<!--") {
            at = lower[lt..].find("-->").map_or(html.len(), |i| lt + i + 3);
            continue;
        }
        let Some(gt) = lower[lt..].find('>').map(|i| lt + i) else {
            return out;
        };
        let tag = &lower[lt + 1..gt];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        at = gt + 1;
        if !tag.starts_with('/') && HTML_HIDDEN.contains(&name) {
            let close = format!("</{name}");
            at = lower[at..]
                .find(&close)
                .and_then(|i| lower[at + i..].find('>').map(|g| at + i + g + 1))
                .unwrap_or(html.len());
        } else if HTML_BLOCKS.contains(&name) && !out.ends_with('\n') {
            out.push('\n');
            chars += 1;
        }
    }
    out.push_str(&decode_entities(&html[at..]));
    out
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
            let c = match &rest[1..semi] {
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "amp" => '&',
                "nbsp" => ' ',
                name => {
                    let code = match name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => name.strip_prefix('#')?.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, semi + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const CORRUPT_ZIP: &[u8] = b"PK\x03\x04 not really a zip";

    #[test]
    fn html_is_read_as_its_text_only() {
        let rows = [
            (
                "a whole page",
                "<!doctype html><html><head><meta charset=utf8><style>body{color:#141413}</style>\
                 <title>Bias Test</title><script>let a = 1 < 2;</script></head><body><!-- note -->\
                 <h1>Shuffle&nbsp;Kinds</h1><p>Caf&#233; &amp; <b>bias</b> results</p><svg><text>x</text></svg></body></html>",
                "Bias Test\nShuffle Kinds\nCafé & bias results",
            ),
            ("tags in capitals", "<SCRIPT>alert(1)</SCRIPT><P>Hi</P>", "Hi"),
            ("a style before a paragraph", "<style>p{}</style><p>Hi</p>", "Hi"),
            ("blocks on their own lines", "one<br>two<div>three</div>", "one\ntwo\nthree"),
            ("non-ASCII text", "<p>Café</p><div>bánh mì</div>", "Café\nbánh mì"),
            ("a script never closed", "Hi<script>let a = 1;", "Hi"),
            ("a comment never closed", "Hi<!-- note", "Hi"),
            ("a tag never closed", "Hi <b", "Hi"),
            ("a closing tag alone", "</script>after", "after"),
            ("no markup", "plain text", "plain text"),
            ("empty", "", ""),
        ];
        for (case, html, expected) in rows {
            assert_eq!(collapse_whitespace(&strip_html(html)), expected, "{case}");
        }
    }

    #[test]
    fn entities_are_decoded_and_broken_ones_kept_as_written() {
        let rows = [
            ("a & b", "a & b"),
            ("a &amp; b", "a & b"),
            ("&lt;b&gt; &quot;x&quot; &apos;y&apos;", "<b> \"x\" 'y'"),
            ("Caf&#233;", "Café"),
            ("Caf&#x00E9;", "Café"),
            ("Caf&#X00e9;", "Café"),
            ("bánh&nbsp;mì", "bánh mì"),
            ("&bogus;", "&bogus;"),
            ("AT&T", "AT&T"),
            ("&amp", "&amp"),
            ("&;", "&;"),
            ("&#xZZ;", "&#xZZ;"),
            ("&#1114112;", "&#1114112;"),
            ("&#xD800;", "&#xD800;"),
            ("& much later;", "& much later;"),
            ("&amp;amp;", "&amp;"),
            ("", ""),
        ];
        for (text, expected) in rows {
            assert_eq!(decode_entities(text), expected, "{text:?}");
        }
    }

    #[test]
    fn office_xml_is_read_as_its_text_with_runs_joined() {
        let rows = [
            (
                "runs split inside a word",
                "<w:p><w:r><w:t>Lin</w:t></w:r><w:r><w:t>ear</w:t></w:r></w:p><w:p><w:r><w:t>Algebra</w:t></w:r></w:p>",
                "Linear Algebra",
            ),
            ("a tab", "<w:t>x</w:t><w:tab/><w:t>y</w:t>", "x y"),
            ("an entity", "<a:t>R&amp;D</a:t>", "R&D"),
            ("a tag never closed", "<w:t>cut</w:t><w:t", "cut"),
            ("empty", "", ""),
        ];
        for (case, xml, expected) in rows {
            let mut out = String::new();
            strip_xml(xml, &mut out);
            assert_eq!(out.trim(), expected, "{case}");
        }
    }

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, text) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    /// `None` writes a corrupt zip.
    type Entries<'a> = Option<&'a [(&'a str, &'a str)]>;

    fn slide(text: &str) -> String {
        format!("<p:sld><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>")
    }

    #[test]
    fn an_office_file_gives_its_text_and_a_corrupt_one_gives_none() {
        let (one, two, ten) = (slide("one"), slide("two"), slide("ten"));
        let rows: &[(&str, &str, Entries, Option<&str>)] = &[
            (
                "a document",
                "docx",
                Some(&[(
                    "word/document.xml",
                    "<w:document><w:body><w:p><w:r><w:t>Linear Algebra</w:t></w:r></w:p><w:p><w:r><w:t>Homework 2</w:t></w:r></w:p></w:body></w:document>",
                )]),
                Some("Linear Algebra Homework 2"),
            ),
            (
                "slides in their order, not the archive's",
                "pptx",
                Some(&[
                    ("ppt/slides/slide10.xml", ten.as_str()),
                    ("ppt/slides/slide1.xml", one.as_str()),
                    ("ppt/slides/slide2.xml", two.as_str()),
                    ("ppt/slideLayouts/slideLayout1.xml", "<a:t>layout</a:t>"),
                    ("ppt/slides/_rels/slide1.xml.rels", "<r>rels</r>"),
                ]),
                Some("one two ten"),
            ),
            (
                "a spreadsheet",
                "xlsx",
                Some(&[(
                    "xl/sharedStrings.xml",
                    "<sst><si><t>Budget</t></si><si><t>2026</t></si></sst>",
                )]),
                Some("Budget 2026"),
            ),
            (
                "a document with no text part",
                "docx",
                Some(&[("docProps/core.xml", "<cp:title>x</cp:title>")]),
                Some(""),
            ),
            ("a corrupt zip", "docx", None, None),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (case, ext, entries, expected) in rows {
            let path = dir.path().join(format!("file.{ext}"));
            match entries {
                Some(entries) => write_zip(&path, entries),
                None => std::fs::write(&path, CORRUPT_ZIP).unwrap(),
            }
            let words = office_text(&path, ext)
                .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
            assert_eq!(words.as_deref(), *expected, "{case}");
        }
    }

    #[test]
    fn ocr_noise_is_told_apart_from_prose() {
        let rows = [
            ("Linear algebra lecture notes", 1.0),
            ("Hello, world!", 1.0),
            ("Café résumé bánh mì", 1.0),
            ("Invoice 2026-11-20 total 1,200.50", 1.0),
            (".;!!;)7°—;J©", 0.0),
            ("Collocations .;!!;)7°—;J© l1ke", 1.0 / 3.0),
            ("— — —", 0.0),
            ("", 0.0),
        ];
        for (text, expected) in rows {
            assert_eq!(plain_word_share(text), expected, "{text:?}");
        }
    }

    #[test]
    fn a_file_is_read_by_its_extension_and_unreadable_ones_give_no_text() {
        let prose = "Linear algebra lecture notes on eigenvalues";
        let rows: &[(&str, Option<&[u8]>, &str)] = &[
            ("notes.txt", Some(prose.as_bytes()), prose),
            ("NOTES.TXT", Some(prose.as_bytes()), prose),
            (
                "spaced.md",
                Some(b"  Linear   algebra \n\n\n lecture   notes on eigenvalues "),
                "Linear algebra\nlecture notes on eigenvalues",
            ),
            (
                "page.html",
                Some(b"<p>Linear algebra</p><script>x</script><p>lecture notes on eigenvalues</p>"),
                "Linear algebra\nlecture notes on eigenvalues",
            ),
            ("short.txt", Some(b"hi there"), ""),
            ("empty.txt", Some(b""), ""),
            (
                "nul.txt",
                Some(b"Linear algebra lecture\0notes on eigenvalues"),
                "",
            ),
            (
                "blob.bin",
                Some(&[0x7f, b'E', b'L', b'F', 0, 1, 2, 0xff, 0xfe]),
                "",
            ),
            ("noextension", Some(prose.as_bytes()), ""),
            ("broken.docx", Some(CORRUPT_ZIP), ""),
            ("notes.pdf", Some(prose.as_bytes()), ""),
            ("missing.txt", None, ""),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes, expected) in rows {
            let path = dir.path().join(name);
            if let Some(bytes) = bytes {
                std::fs::write(&path, bytes).unwrap();
            }
            let content = read(&path, name, None, None);
            assert_eq!(content.body, *expected, "{name}");
            assert_eq!(content.file_name, *name, "{name}");
            assert!(!content.scanned, "{name}");
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// Built from the pieces the strippers look for, so their edge cases
        /// come up: comments, hidden tags, unclosed tags and entities.
        fn markup() -> impl Strategy<Value = String> {
            let piece = prop_oneof![
                Just("<!--".to_string()),
                Just("-->".to_string()),
                "</?(script|style|p|br|div|w:t|a:p|si)[ a-z=\"/]{0,4}>?",
                "&(#[xX]?[0-9a-fA-F]{0,9}|amp|lt|nbsp|[a-z]{0,10});?",
                "[<>&;é漢 a-zA-Z]{0,4}",
            ];
            prop_oneof![
                any::<String>(),
                prop::collection::vec(piece, 0..24).prop_map(|pieces| pieces.concat()),
            ]
        }

        proptest! {
            #[test]
            fn html_and_xml_of_any_text_are_stripped_without_panicking(text in markup()) {
                strip_html(&text);
                strip_xml(&text, &mut String::new());
                decode_entities(&text);
            }
        }
    }
}
