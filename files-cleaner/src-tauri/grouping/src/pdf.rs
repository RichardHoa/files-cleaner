//! Needs PDFium and Tesseract, so no test reaches it; it is left out of the
//! coverage report with `llama.rs` and `ocr.rs`.

use pdfium_render::prelude::{PdfRenderConfig, Pdfium};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::read::{plain_word_share, prose, truncate, MAX_CHARS};
use crate::{ocr, trace};

const PDF_TIMEOUT: Duration = Duration::from_secs(10);
/// The rest of the document is never decoded.
const PDF_PAGES: i32 = 3;
const OCR_TIMEOUT: Duration = Duration::from_secs(45);
/// OCR takes a second or more per page.
const OCR_PAGES: i32 = 2;
/// Pixels per point (216 dpi), capped by `OCR_MAX_PIXELS` on a side.
const OCR_SCALE: f32 = 3.0;
const OCR_MAX_PIXELS: i32 = 3000;

/// Below this share the text layer is garbled, as when a font maps glyphs to
/// the wrong characters ("Collocations" reads `.;!!;)7°—;J©`).
const PDF_PLAIN_WORDS: f32 = 0.5;

const PDF_POLL: Duration = Duration::from_millis(20);

/// The body, and whether it is scanned: no text layer, and OCR couldn't read
/// it either.
pub(crate) fn read(pdfium: &Path, path: &Path, tessdata: Option<&Path>) -> (String, bool) {
    let Some(layer) = pdf_text(pdfium, path, PdfReading::TextLayer, None) else {
        return (String::new(), false);
    };
    let layer = prose(Some(layer));
    let has_text = !layer.is_empty();
    if has_text && plain_word_share(&layer) >= PDF_PLAIN_WORDS {
        return (layer, false);
    }
    // Next to no text means pages of images; garbled text still shows right.
    // Both can be read as pictures.
    let ocr = prose(
        tessdata.and_then(|tessdata| pdf_text(pdfium, path, PdfReading::Ocr, Some(tessdata))),
    );
    let scanned = ocr.is_empty() && !has_text;
    (ocr, scanned)
}

#[derive(Clone, Copy)]
enum PdfReading {
    TextLayer,
    Ocr,
}

impl PdfReading {
    fn flag(self) -> &'static str {
        match self {
            PdfReading::TextLayer => "--read-pdf",
            PdfReading::Ocr => "--ocr-pdf",
        }
    }

    fn timeout(self) -> Duration {
        match self {
            PdfReading::TextLayer => PDF_TIMEOUT,
            PdfReading::Ocr => OCR_TIMEOUT,
        }
    }
}

/// PDFium and Tesseract are C++ and can crash or hang on odd files, so a child
/// process runs them and can be killed.
fn pdf_text(
    pdfium: &Path,
    path: &Path,
    reading: PdfReading,
    tessdata: Option<&Path>,
) -> Option<String> {
    let mut child = Command::new(std::env::current_exe().ok()?)
        .arg(reading.flag())
        .arg(pdfium)
        .arg(path)
        .args(tessdata)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        // Piped only when tracing reads it.
        .stderr(if trace::enabled() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .ok()?;
    let started = Instant::now();
    // The output is capped well under a pipe's buffer, so the child never
    // blocks while we wait.
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break "done",
            Ok(Some(_)) | Err(_) => break "failed",
            Ok(None) if started.elapsed() >= reading.timeout() => {
                let _ = child.kill();
                let _ = child.wait();
                break "timed out";
            }
            Ok(None) => std::thread::sleep(PDF_POLL),
        }
    };
    if let Some(mut stderr) = child.stderr.take() {
        let mut steps = String::new();
        let _ = stderr.read_to_string(&mut steps);
        let steps: String = steps.lines().map(|l| format!("    {l}\n")).collect();
        trace::time(&format!(
            "  {}: {outcome} after {}\n{steps}",
            reading.flag(),
            trace::secs(started.elapsed())
        ));
    }
    if outcome != "done" {
        return None;
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    Some(text)
}

/// `main` must call this first: the app is its own PDF child.
pub fn pdf_child_main() -> Option<i32> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let reading = [PdfReading::TextLayer, PdfReading::Ocr]
        .into_iter()
        .find(|r| args.get(1).is_some_and(|a| a == r.flag()))?;
    let (Some(pdfium), Some(path)) = (args.get(2), args.get(3)) else {
        return Some(1);
    };
    let tessdata = args.get(4).map(Path::new);
    // A crash here only ends this process; the parent sees a failure.
    Some(
        match pdf_child(Path::new(pdfium), Path::new(path), reading, tessdata) {
            Ok(()) => 0,
            Err(_) => 1,
        },
    )
}

/// As each step ends, so the parent sees how far a child it killed got.
fn pdf_child(
    pdfium: &Path,
    path: &Path,
    reading: PdfReading,
    tessdata: Option<&Path>,
) -> Result<(), String> {
    let step = Instant::now();
    let pdfium = Pdfium::new(Pdfium::bind_to_library(pdfium).map_err(|e| e.to_string())?);
    // Seekable, not read into memory: PDFium reads only the pages asked for, so
    // a 2 GB PDF costs about what a 2 MB one does.
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| e.to_string())?;
    let pages = doc.pages();
    eprintln!(
        "load PDFium and open ({} pages): {}",
        pages.len(),
        trace::secs(step.elapsed())
    );
    let render = PdfRenderConfig::new()
        .scale_page_by_factor(OCR_SCALE)
        .set_maximum_width(OCR_MAX_PIXELS)
        .set_maximum_height(OCR_MAX_PIXELS);
    let (count, ocr) = match reading {
        PdfReading::TextLayer => (PDF_PAGES, None),
        PdfReading::Ocr => {
            let step = Instant::now();
            let ocr = tessdata
                .and_then(ocr::Reader::new)
                .ok_or("no OCR languages")?;
            eprintln!("load Tesseract: {}", trace::secs(step.elapsed()));
            (OCR_PAGES, Some(ocr))
        }
    };
    let mut text = String::new();
    for index in 0..pages.len().min(count) {
        let step = Instant::now();
        let page = pages.get(index).map_err(|e| e.to_string())?;
        match reading {
            PdfReading::TextLayer => {
                text.push_str(&page.text().map_err(|e| e.to_string())?.all());
                eprintln!(
                    "page {}: text layer {}",
                    index + 1,
                    trace::secs(step.elapsed())
                );
            }
            PdfReading::Ocr => {
                let bitmap = page
                    .render_with_config(&render)
                    .map_err(|e| e.to_string())?;
                eprintln!(
                    "page {}: render {}x{} {}",
                    index + 1,
                    bitmap.width(),
                    bitmap.height(),
                    trace::secs(step.elapsed())
                );
                let step = Instant::now();
                let image = ocr::Page {
                    width: bitmap.width() as u32,
                    height: bitmap.height() as u32,
                    rgba: bitmap.as_rgba_bytes(),
                };
                let ocr = ocr.as_ref().ok_or("no OCR")?;
                text.push_str(&ocr.recognize(&image).ok_or("OCR failed")?);
                eprintln!("page {}: OCR {}", index + 1, trace::secs(step.elapsed()));
            }
        }
        text.push('\n');
        if text.chars().count() >= MAX_CHARS {
            break;
        }
    }
    print!("{}", truncate(&text, MAX_CHARS));
    Ok(())
}
