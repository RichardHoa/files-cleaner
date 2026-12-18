//! All of the app's network access, so it can be audited in one place
//! (`tests/network.rs` enforces it). Redirects are followed by hand, so each
//! hop is checked against the allowed hosts.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use files_cleaner_core::{self as core, Hop};
use ureq::http::Response;
use ureq::Body;

/// A stalled download fails instead of hanging, so the user can resume it.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: u32 = 5;

pub enum Fetched {
    Complete,
    /// What's downloaded so far is kept, to resume from.
    Stopped,
}

enum Request {
    Head,
    Get { from: u64 },
}

/// Resumes where `partial` stopped. Checking the contents is the caller's job.
pub fn fetch(
    url: &str,
    size: u64,
    partial: &Path,
    stop: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(),
) -> Result<Fetched, String> {
    let failed = |e: &dyn std::fmt::Display| e.to_string();
    let mut offset = fs::metadata(partial).map(|m| m.len()).unwrap_or(0);
    if offset > size {
        fs::remove_file(partial).map_err(|e| failed(&e))?;
        offset = 0;
    }
    if offset < size {
        let response = request(Request::Get { from: offset }, url)?;
        let resumed = match response.status().as_u16() {
            206 => {
                let range = header(&response, "content-range");
                if !range.is_some_and(|range| range.starts_with(&format!("bytes {offset}-"))) {
                    return Err(failed(&"the server sent the wrong part of the file"));
                }
                true
            }
            // The server ignored the range: start again.
            200 => false,
            code => return Err(failed(&format!("the server answered {code}"))),
        };
        let mut out = OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(partial)
            .map_err(|e| failed(&e))?;
        let mut body = response.into_body().into_reader();
        let mut buffer = vec![0; 256 * 1024];
        loop {
            if stop() {
                return Ok(Fetched::Stopped);
            }
            let read = body.read(&mut buffer).map_err(|e| failed(&e))?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read]).map_err(|e| failed(&e))?;
            progress();
        }
        out.sync_all().map_err(|e| failed(&e))?;
    }
    if fs::metadata(partial).map_err(|e| failed(&e))?.len() != size {
        // A wrong file is never resumed: the next try starts again.
        let _ = fs::remove_file(partial);
        return Err(failed(&"the file came out the wrong size; try again"));
    }
    Ok(Fetched::Complete)
}

/// Also finds out, before a download starts, whether it needs a login.
pub fn remote_size(url: &str) -> Result<u64, String> {
    let response =
        request(Request::Head, url).map_err(|e| format!("Couldn't reach Hugging Face: {e}"))?;
    match response.status().as_u16() {
        200 => header(&response, "content-length")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| "Hugging Face didn't say how big the file is.".to_string()),
        // Gated and private models, and repos that don't exist, all ask for a login.
        401 | 403 => Err("This model needs a Hugging Face login; pick a public one.".to_string()),
        404 => Err("Hugging Face has no file at that link.".to_string()),
        code => Err(format!("Hugging Face answered {code}.")),
    }
}

/// `url` and each hop are checked before anything is sent to them.
fn request(what: Request, url: &str) -> Result<Response<Body>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(STALL_TIMEOUT))
        .timeout_per_read(Some(STALL_TIMEOUT))
        .http_status_as_error(false)
        // Redirects are followed below, each hop checked.
        .max_redirects(0)
        .build()
        .into();
    check_first(url)?;
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let response = match what {
            Request::Head => agent.head(&url).call(),
            Request::Get { from } => agent
                .get(&url)
                .header("Range", format!("bytes={from}-"))
                .call(),
        }
        .map_err(|e| e.to_string())?;
        if !response.status().is_redirection() {
            return Ok(response);
        }
        let location =
            header(&response, "location").ok_or("the server redirected without saying where")?;
        url = core::follow_redirect(&url, location)
            .map_err(|reason| format!("a redirect was refused: {reason}"))?;
    }
    Err("the server redirected too many times".to_string())
}

/// Tests serve files from 127.0.0.1 over plain HTTP. `cfg(test)` exists only
/// in this crate's own unit tests, so a shipped build never takes it.
#[cfg(test)]
fn check_first(url: &str) -> Result<(), String> {
    if url.starts_with("http://127.0.0.1:") {
        return Ok(());
    }
    core::check_download(url, Hop::First)
}

#[cfg(not(test))]
fn check_first(url: &str) -> Result<(), String> {
    core::check_download(url, Hop::First)
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name).and_then(|v| v.to_str().ok())
}

/// A plain-HTTP server on 127.0.0.1. Here, as this is the one file allowed to
/// use the network (`tests/network.rs`).
#[cfg(test)]
pub(crate) mod test_server {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    #[derive(Clone)]
    pub enum Reply {
        File {
            bytes: Vec<u8>,
            ranges: bool,
            /// Sent in pieces this far apart, so a download can be paused midway.
            pace: Option<Duration>,
            /// The first answer stops after this many bytes, as a dropped
            /// connection would.
            cut_first_after: Option<usize>,
        },
        Status(u16),
        /// 200 with no `Content-Length`.
        NoLength,
        Redirect(String),
    }

    impl Reply {
        pub fn file(bytes: &[u8]) -> Reply {
            Reply::File {
                bytes: bytes.to_vec(),
                ranges: true,
                pace: None,
                cut_first_after: None,
            }
        }
    }

    pub struct Server {
        port: u16,
        /// Each request as "METHOD /path from", `from` being its Range start.
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        pub fn start(routes: Vec<(&str, Reply)>) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let routes: Arc<Vec<(String, Reply)>> = Arc::new(
                routes
                    .into_iter()
                    .map(|(path, reply)| (path.to_string(), reply))
                    .collect(),
            );
            let requests = Arc::new(Mutex::new(Vec::new()));
            let answered = Arc::new(AtomicUsize::new(0));
            let log = Arc::clone(&requests);
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let routes = Arc::clone(&routes);
                    let log = Arc::clone(&log);
                    let answered = Arc::clone(&answered);
                    thread::spawn(move || answer(stream, &routes, &log, &answered));
                }
            });
            Server { port, requests }
        }

        pub fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{path}", self.port)
        }

        pub fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }
    }

    fn answer(
        stream: TcpStream,
        routes: &[(String, Reply)],
        log: &Mutex<Vec<String>>,
        answered: &AtomicUsize,
    ) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let mut from = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(range) = lower.strip_prefix("range: bytes=") {
                from = range.trim().trim_end_matches('-').parse().unwrap_or(0);
            }
        }
        log.lock().unwrap().push(format!("{method} {path} {from}"));
        let reply = routes
            .iter()
            .find(|(route, _)| *route == path)
            .map(|(_, reply)| reply.clone())
            .unwrap_or(Reply::Status(404));
        let mut out = stream;
        let head = |out: &mut TcpStream, status: &str, headers: &str| {
            let _ = write!(
                out,
                "HTTP/1.1 {status}\r\nConnection: close\r\n{headers}\r\n"
            );
        };
        match reply {
            Reply::Status(code) => {
                head(&mut out, &format!("{code} Status"), "Content-Length: 0\r\n")
            }
            Reply::NoLength => head(&mut out, "200 OK", ""),
            Reply::Redirect(to) => head(
                &mut out,
                "302 Found",
                &format!("Location: {to}\r\nContent-Length: 0\r\n"),
            ),
            Reply::File {
                bytes,
                ranges,
                pace,
                cut_first_after,
            } => {
                let total = bytes.len();
                let from = if ranges && from < total { from } else { 0 };
                let body = &bytes[from..];
                let length = format!("Content-Length: {}\r\n", body.len());
                if from > 0 {
                    let range = format!("Content-Range: bytes {from}-{}/{total}\r\n", total - 1);
                    head(&mut out, "206 Partial Content", &(length + &range));
                } else {
                    head(&mut out, "200 OK", &length);
                }
                if method == "HEAD" {
                    return;
                }
                let first = answered.fetch_add(1, Ordering::SeqCst) == 0;
                let sent = match cut_first_after {
                    Some(cut) if first => &body[..cut.min(body.len())],
                    _ => body,
                };
                match pace {
                    Some(pause) => {
                        for piece in sent.chunks(1024) {
                            if out.write_all(piece).is_err() {
                                return;
                            }
                            let _ = out.flush();
                            thread::sleep(pause);
                        }
                    }
                    None => {
                        let _ = out.write_all(sent);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_server::{Reply, Server};
    use super::*;

    fn never_stop() -> bool {
        false
    }

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn a_partial_file_is_resumed_from_where_it_stopped() {
        let server = Server::start(vec![("/model", Reply::file(b"0123456789"))]);
        let dir = folder();
        let partial = dir.path().join("model.part");
        fs::write(&partial, b"0123").unwrap();

        let fetched = fetch(&server.url("/model"), 10, &partial, &never_stop, &mut || {});

        assert!(matches!(fetched, Ok(Fetched::Complete)));
        assert_eq!(fs::read(&partial).unwrap(), b"0123456789");
        assert_eq!(server.requests(), ["GET /model 4"]);
    }

    #[test]
    fn a_server_that_ignores_the_range_is_downloaded_again_from_the_start() {
        let reply = Reply::File {
            bytes: b"0123456789".to_vec(),
            ranges: false,
            pace: None,
            cut_first_after: None,
        };
        let server = Server::start(vec![("/model", reply)]);
        let dir = folder();
        let partial = dir.path().join("model.part");
        fs::write(&partial, b"0123").unwrap();

        let fetched = fetch(&server.url("/model"), 10, &partial, &never_stop, &mut || {});

        assert!(matches!(fetched, Ok(Fetched::Complete)));
        assert_eq!(fs::read(&partial).unwrap(), b"0123456789");
    }

    #[test]
    fn a_file_of_the_wrong_size_is_deleted_so_the_next_try_starts_again() {
        let server = Server::start(vec![("/model", Reply::file(b"012345"))]);
        let dir = folder();
        let partial = dir.path().join("model.part");

        let fetched = fetch(&server.url("/model"), 10, &partial, &never_stop, &mut || {});

        assert!(fetched.is_err_and(|e| e.contains("wrong size")));
        assert!(!partial.exists());
    }

    #[test]
    fn a_dropped_connection_keeps_what_came_so_it_can_be_resumed() {
        let reply = Reply::File {
            bytes: b"0123456789".to_vec(),
            ranges: true,
            pace: None,
            cut_first_after: Some(4),
        };
        let server = Server::start(vec![("/model", reply)]);
        let dir = folder();
        let partial = dir.path().join("model.part");

        let dropped = fetch(&server.url("/model"), 10, &partial, &never_stop, &mut || {});
        assert!(dropped.is_err());
        assert_eq!(fs::read(&partial).unwrap(), b"0123");

        let resumed = fetch(&server.url("/model"), 10, &partial, &never_stop, &mut || {});
        assert!(matches!(resumed, Ok(Fetched::Complete)));
        assert_eq!(fs::read(&partial).unwrap(), b"0123456789");
    }

    #[test]
    fn a_server_error_is_reported_with_its_code() {
        let server = Server::start(vec![("/model", Reply::Status(500))]);
        let dir = folder();

        let fetched = fetch(
            &server.url("/model"),
            10,
            &dir.path().join("model.part"),
            &never_stop,
            &mut || {},
        );

        assert!(fetched.is_err_and(|e| e.contains("500")));
    }

    #[test]
    fn a_redirect_to_a_host_that_isnt_allowed_is_refused() {
        let server = Server::start(vec![(
            "/model",
            Reply::Redirect("https://downloads.example.com/model".to_string()),
        )]);
        let dir = folder();

        let fetched = fetch(
            &server.url("/model"),
            10,
            &dir.path().join("model.part"),
            &never_stop,
            &mut || {},
        );

        assert!(fetched.is_err_and(|e| e.contains("redirect was refused")));
    }

    #[test]
    fn the_size_comes_from_the_servers_answer_and_each_refusal_says_why() {
        let server = Server::start(vec![
            ("/public", Reply::file(b"0123456789")),
            ("/gated", Reply::Status(401)),
            ("/private", Reply::Status(403)),
            ("/missing", Reply::Status(404)),
            ("/unsized", Reply::NoLength),
        ]);

        assert_eq!(remote_size(&server.url("/public")), Ok(10));
        for gated in ["/gated", "/private"] {
            let refused = remote_size(&server.url(gated)).unwrap_err();
            assert!(refused.contains("login"), "{gated}: {refused}");
        }
        assert!(remote_size(&server.url("/missing")).is_err_and(|e| e.contains("no file")));
        assert!(remote_size(&server.url("/unsized")).is_err_and(|e| e.contains("how big")));
    }
}
