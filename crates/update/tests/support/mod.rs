// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the integration tests run `kori-update` against: a scratch home, a
//! loopback HTTP feed that records every request, and the signed fixtures.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

pub fn release(name: &str) -> PathBuf {
    fixtures().join("releases").join(name)
}

pub fn key(name: &str) -> PathBuf {
    fixtures().join("keys").join(format!("{name}.pub"))
}

/// A scratch home directory, removed when dropped.
pub struct Sandbox {
    pub root: PathBuf,
    /// The `.pub` files `KORI_UPDATE_TEST_PUBKEYS` lists.
    pub keys: Vec<PathBuf>,
}

impl Sandbox {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "kori-update-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            root,
            keys: vec![key("current"), key("next")],
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        self.root.join("config/kori")
    }

    pub fn state_dir(&self) -> PathBuf {
        self.root.join("state/kori")
    }

    /// `kori-update` with this home and nothing inherited that could reach
    /// past it: no proxy, no feed override, no real XDG directory.
    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kori-update"));
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env(
                "KORI_UPDATE_TEST_PUBKEYS",
                std::env::join_paths(&self.keys).unwrap(),
            );
        command
    }

    pub fn run(&self, arguments: &[&str]) -> Run {
        Run::from(self.command().args(arguments).output().unwrap())
    }

    pub fn run_against(&self, feed: &Server, arguments: &[&str]) -> Run {
        Run::from(
            self.command()
                .env("KORI_UPDATE_FEED_URL", feed.base())
                .args(arguments)
                .output()
                .unwrap(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What one run printed and how it exited.
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

impl Run {
    /// The single event line, parsed.
    pub fn event(&self) -> serde_json::Value {
        let lines: Vec<&str> = self.stdout.lines().collect();
        assert_eq!(
            lines.len(),
            1,
            "expected one line, got {:?} ({})",
            lines,
            self.stderr
        );
        let value: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(value["schema"], 1, "{}", lines[0]);
        value
    }

    pub fn assert_event(&self, event: &str) -> serde_json::Value {
        let value = self.event();
        assert_eq!(value["event"], event, "{} / {}", self.stdout, self.stderr);
        value
    }

    pub fn assert_reason(&self, event: &str, reason: &str) {
        let value = self.assert_event(event);
        assert_eq!(value["reason"], reason, "{} / {}", self.stdout, self.stderr);
    }
}

/// One canned answer.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub fn file(path: &Path) -> Self {
        Self::ok(std::fs::read(path).unwrap())
    }

    pub fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            headers: vec![("Location".into(), location.into())],
            body: Vec::new(),
        }
    }
}

/// One request as the server read it.
#[derive(Debug, Clone)]
pub struct Request {
    pub line: String,
    pub path: String,
    /// Header names lowercased.
    pub headers: HashMap<String, String>,
}

/// A loopback HTTP/1.1 server answering from a route table, and recording
/// every connection and request. An unknown path answers 404. In `silent`
/// mode it accepts connections and never answers.
pub struct Server {
    port: u16,
    routes: Arc<Mutex<HashMap<String, Reply>>>,
    pub requests: Arc<Mutex<Vec<Request>>>,
    pub connections: Arc<AtomicUsize>,
}

impl Server {
    pub fn start() -> Self {
        Self::spawn(false)
    }

    pub fn silent() -> Self {
        Self::spawn(true)
    }

    fn spawn(silent: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
        let requests: Arc<Mutex<Vec<Request>>> = Arc::default();
        let connections = Arc::new(AtomicUsize::new(0));
        let (r, q, c) = (routes.clone(), requests.clone(), connections.clone());
        thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                c.fetch_add(1, Ordering::SeqCst);
                if silent {
                    held.push(stream);
                    continue;
                }
                let (r, q) = (r.clone(), q.clone());
                thread::spawn(move || serve(stream, &r, &q));
            }
        });
        Self {
            port,
            routes,
            requests,
            connections,
        }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn route(&self, path: &str, reply: Reply) -> &Self {
        self.routes.lock().unwrap().insert(path.into(), reply);
        self
    }

    /// Serves a fixture release's manifest and signature at the root.
    pub fn serve_release(&self, dir: &Path) -> &Self {
        self.route("/SHA256SUMS", Reply::file(&dir.join("SHA256SUMS")));
        self.route(
            "/SHA256SUMS.minisig",
            Reply::file(&dir.join("SHA256SUMS.minisig")),
        );
        self
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.path.clone())
            .collect()
    }

    pub fn connection_count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

fn serve(
    stream: TcpStream,
    routes: &Mutex<HashMap<String, Reply>>,
    requests: &Mutex<Vec<Request>>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end().to_owned();
        let mut headers = HashMap::new();
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                return;
            }
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
            }
        }
        let path = line.split(' ').nth(1).unwrap_or("").to_owned();
        requests.lock().unwrap().push(Request {
            line: line.clone(),
            path: path.clone(),
            headers,
        });
        let reply = routes.lock().unwrap().get(&path).cloned().unwrap_or(Reply {
            status: 404,
            headers: Vec::new(),
            body: b"not found".to_vec(),
        });
        let mut head = format!(
            "HTTP/1.1 {} X\r\nContent-Length: {}\r\n",
            reply.status,
            reply.body.len()
        );
        for (name, value) in &reply.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        if stream.write_all(head.as_bytes()).is_err() || stream.write_all(&reply.body).is_err() {
            return;
        }
    }
}

/// An HTTP proxy that records the target of every `CONNECT` and refuses it,
/// so a run pointed at the real feed reaches nothing past this machine.
pub struct RecordingProxy {
    port: u16,
    pub targets: Arc<Mutex<Vec<String>>>,
}

impl RecordingProxy {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let targets: Arc<Mutex<Vec<String>>> = Arc::default();
        let t = targets.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                t.lock().unwrap().push(line.trim_end().to_owned());
                let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
            }
        });
        Self { port, targets }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn targets(&self) -> Vec<String> {
        self.targets.lock().unwrap().clone()
    }
}
