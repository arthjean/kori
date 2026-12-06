// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the integration tests run `kori-update` against: a scratch home, a
//! loopback HTTP feed that records every request, and the signed fixtures.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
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

/// An unpacked release tarball in the layout `packaging/stage.sh` writes,
/// whose programs are scripts printing `<name> <version>`, except
/// `kori-update` when `updater` names a binary to copy in.
pub fn tarball_tree(tree: &Path, version: &str, updater: Option<&Path>) {
    use std::os::unix::fs::PermissionsExt;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let write = |path: &str, bytes: &[u8], mode: u32| {
        let path = tree.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for binary in ["kori", "korid", "korictl", "kori-update"] {
        write(
            &format!("bin/{binary}"),
            format!("#!/bin/sh\necho '{binary} {version}'\n").as_bytes(),
            0o755,
        );
    }
    if let Some(updater) = updater {
        write("bin/kori-update", &std::fs::read(updater).unwrap(), 0o755);
    }
    for (source, target) in [
        (
            "packaging/systemd/korid-session.service",
            "lib/systemd/user/korid.service",
        ),
        (
            "packaging/udev/70-kori.rules",
            "lib/udev/rules.d/70-kori.rules",
        ),
        (
            "packaging/desktop/kori.desktop",
            "share/applications/kori.desktop",
        ),
        (
            "packaging/icons/kori.svg",
            "share/icons/hicolor/scalable/apps/kori.svg",
        ),
        (
            "packaging/desktop/io.github.arthjean.kori.metainfo.xml",
            "share/metainfo/io.github.arthjean.kori.metainfo.xml",
        ),
        ("LICENSE", "LICENSE"),
        ("README.md", "README.md"),
    ] {
        write(target, &std::fs::read(repo.join(source)).unwrap(), 0o644);
    }
    write(
        "install.sh",
        &std::fs::read(repo.join("packaging/install.sh")).unwrap(),
        0o755,
    );
    write("VERSION", format!("{version}\n").as_bytes(), 0o644);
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

    /// What `/` is to the `kori-update` this sandbox runs.
    pub fn system_root(&self) -> PathBuf {
        self.root.join("system")
    }

    /// `~/.local`, the default prefix.
    pub fn prefix(&self) -> PathBuf {
        self.root.join(".local")
    }

    pub fn unit_file(&self) -> PathBuf {
        self.root.join("config/systemd/user/korid.service")
    }

    /// The state file, parsed.
    pub fn state(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.state_dir().join("update.json")).unwrap())
            .unwrap()
    }

    /// This build's `kori-update` with this home and nothing inherited that
    /// could reach past it: no proxy, no feed override, no real XDG directory.
    pub fn command(&self) -> Command {
        self.command_for(Path::new(env!("CARGO_BIN_EXE_kori-update")))
    }

    /// `program` run the way `command` runs this build's binary.
    pub fn command_for(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            // Detection reads /usr and /etc under this tree, never the
            // machine's own.
            .env("KORI_UPDATE_ROOT", self.system_root())
            .env(
                "KORI_UPDATE_TEST_PUBKEYS",
                std::env::join_paths(&self.keys).unwrap(),
            );
        command
    }

    /// The stable `kori-update` of the default prefix, as the window runs it.
    pub fn stable(&self) -> Command {
        self.command_for(&self.prefix().join("bin/kori-update"))
    }

    /// Runs `packaging/install.sh` from an unpacked tarball tree, with this
    /// sandbox as the home directory.
    pub fn install_sh(&self, tree: &Path, prefix: Option<&Path>) -> Output {
        let mut command = Command::new(tree.join("install.sh"));
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"));
        if let Some(prefix) = prefix {
            command.env("PREFIX", prefix);
        }
        command.output_retry().unwrap()
    }

    /// Unpacks a release tree for `version` under this sandbox and returns
    /// it. `updater` replaces the scripted `kori-update`.
    pub fn tree(&self, version: &str, updater: Option<&Path>) -> PathBuf {
        let tree = self
            .root
            .join(format!("unpacked/kori-{version}-x86_64-linux"));
        tarball_tree(&tree, version, updater);
        tree
    }

    /// A version-`version` install made by `install.sh`, whose `kori-update`
    /// is this build's.
    pub fn install_version(&self, version: &str) {
        let tree = self.tree(version, Some(Path::new(env!("CARGO_BIN_EXE_kori-update"))));
        let output = self.install_sh(&tree, None);
        assert!(output.status.success(), "{output:?}");
    }

    /// What `<prefix>/bin/kori --version` prints, trimmed, or why it could not.
    pub fn kori_version(&self) -> String {
        match Command::new(self.prefix().join("bin/kori"))
            .arg("--version")
            .output_retry()
        {
            Ok(output) if output.status.success() => {
                String::from_utf8(output.stdout).unwrap().trim().to_owned()
            }
            other => format!("broken: {other:?}"),
        }
    }

    pub fn run(&self, arguments: &[&str]) -> Run {
        Run::from(self.command().args(arguments).output_retry().unwrap())
    }

    pub fn run_against(&self, feed: &Server, arguments: &[&str]) -> Run {
        Run::from(
            self.command()
                .env("KORI_UPDATE_FEED_URL", feed.base())
                .args(arguments)
                .output_retry()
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
        let value: serde_json::Value = serde_json::from_str(lines[0])
            .unwrap_or_else(|e| panic!("{e}: {:?} / {}", lines[0], self.stderr));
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
    pub body: Arc<Vec<u8>>,
    pub framing: Framing,
}

/// How the body is delimited and delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// A `Content-Length` header, then the whole body.
    Length,
    /// No length: the body runs until the server closes the connection, so
    /// only the bytes received can tell the client how large it is.
    UntilClose,
    /// The announced length, then this many bytes, then nothing for a minute.
    Stall(usize),
}

impl Reply {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: Arc::new(body.into()),
            framing: Framing::Length,
        }
    }

    pub fn framed(mut self, framing: Framing) -> Self {
        self.framing = framing;
        self
    }

    pub fn file(path: &Path) -> Self {
        Self::ok(std::fs::read(path).unwrap())
    }

    pub fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            headers: vec![("Location".into(), location.into())],
            body: Arc::default(),
            framing: Framing::Length,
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

    /// Serves every file of a fixture release at the root: its manifest, its
    /// signature, and its tarball when it has one.
    pub fn serve_release(&self, dir: &Path) -> &Self {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            self.route(&format!("/{name}"), Reply::file(&path));
        }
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
            body: Arc::new(b"not found".to_vec()),
            framing: Framing::Length,
        });
        let mut head = format!("HTTP/1.1 {} X\r\n", reply.status);
        if reply.framing == Framing::UntilClose {
            head.push_str("Connection: close\r\n");
        } else {
            head.push_str(&format!("Content-Length: {}\r\n", reply.body.len()));
        }
        for (name, value) in &reply.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        let body = match reply.framing {
            Framing::Stall(sent) => &reply.body[..sent],
            _ => &reply.body[..],
        };
        if stream.write_all(head.as_bytes()).is_err() || stream.write_all(body).is_err() {
            return;
        }
        match reply.framing {
            Framing::Length => {}
            Framing::UntilClose => return,
            Framing::Stall(_) => {
                let _ = stream.flush();
                thread::sleep(std::time::Duration::from_secs(60));
                return;
            }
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

/// `Command::output`, retried while the program is busy being written.
///
/// The tests write executables and run them while other tests fork in
/// parallel. A child forked between another thread's `open` for writing and
/// its `exec` holds that descriptor for an instant, and the kernel refuses to
/// execute a file open for writing (`ETXTBSY`). The window is microseconds;
/// retrying is the usual answer, since the descriptor goes at the next exec.
pub trait OutputRetry {
    fn output_retry(&mut self) -> std::io::Result<Output>;
}

impl OutputRetry for Command {
    fn output_retry(&mut self) -> std::io::Result<Output> {
        let mut attempts = 0;
        loop {
            match self.output() {
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 100 =>
                {
                    attempts += 1;
                    thread::sleep(std::time::Duration::from_millis(10));
                }
                result => return result,
            }
        }
    }
}

/// A private bus, stopped when dropped. The restart tests use it as the
/// session bus, the package tests as the system bus.
pub struct Bus {
    daemon: Child,
    pub address: String,
}

impl Bus {
    pub fn start(dir: &Path) -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .arg(format!("--address=unix:path={}", dir.join("bus").display()))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is needed to run the D-Bus tests");
        let mut line = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        Self {
            daemon,
            address: line.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
