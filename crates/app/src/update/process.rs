// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where `kori-update` is, how a run of it is read, and how the restart is
//! handed to it.
//!
//! A run's stdout is read on a thread of its own and forwarded line by line
//! over a channel the window awaits, so the window's thread never blocks on a
//! pipe. Nothing here goes through a shell.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

/// The longest line read from the updater. The longest it prints is `notes`,
/// 64 KiB of text that JSON escaping can at most sextuple.
const MAX_LINE: u64 = 512 * 1024;

/// Where the window finds its updater and keeps what it has shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterSetup {
    /// The stable `kori-update` of this install, or `None` when there is
    /// none to run.
    pub program: Option<PathBuf>,
    /// The file recording which restart outcome was already shown.
    pub seen_file: Option<PathBuf>,
    /// Whether the window quits once the orchestrator is started. Off only
    /// in tests, which drive a window they must keep.
    pub quit_after_restart: bool,
}

impl UpdaterSetup {
    /// The updater beside this window, and the state directory of this
    /// session.
    pub fn from_env() -> Self {
        let exe = std::fs::canonicalize("/proc/self/exe")
            .or_else(|_| std::env::current_exe())
            .ok();
        Self {
            program: exe
                .as_deref()
                .and_then(stable_updater)
                .filter(|path| is_executable(path)),
            seen_file: state_dir().map(|dir| dir.join("update-seen")),
            quit_after_restart: true,
        }
    }

    /// No updater, as on a machine that never installed one.
    pub fn absent() -> Self {
        Self {
            program: None,
            seen_file: None,
            quit_after_restart: true,
        }
    }
}

/// The stable `kori-update` path for a window running from `exe`.
///
/// A tarball install runs `<root>/lib/kori/<version>/bin/kori`, and its
/// stable updater is `<root>/bin/kori-update`, which follows `current`: the
/// versioned one beside the window would be the old release after an update.
/// Every other install keeps the two side by side (`/usr/bin`, a flat
/// `~/.local/bin`, a build directory).
pub fn stable_updater(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let versioned = bin.parent()?;
    let lib_kori = versioned.parent()?;
    let is_tarball = bin.file_name()? == "bin"
        && versioned
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_version)
        && lib_kori.file_name()? == "kori"
        && lib_kori.parent()?.file_name()? == "lib";
    if is_tarball {
        Some(lib_kori.parent()?.parent()?.join("bin/kori-update"))
    } else {
        Some(bin.join("kori-update"))
    }
}

/// `MAJOR.MINOR.PATCH`, with an optional pre-release or build suffix.
fn is_version(name: &str) -> bool {
    let core = name.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// `$XDG_STATE_HOME/kori`, as `kori-update` resolves it.
fn state_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local/state"))
        })?;
    Some(base.join("kori"))
}

/// What a run sends the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// One line of stdout, without its newline.
    Line(String),
    /// The run ended; `code` is its exit status when it exited normally.
    Exit { code: Option<i32> },
}

/// Starts `program` with `arguments`, and returns the channel its lines and
/// its exit arrive on. A program that cannot be started is an exit with no
/// line, which the machine reads as an updater that stopped without
/// answering.
pub fn run(program: &Path, arguments: &[String]) -> UnboundedReceiver<Message> {
    let (sender, receiver) = unbounded();
    let child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn();
    let spawned = std::thread::Builder::new()
        .name("kori-update-reader".into())
        .spawn(move || {
            let mut child = match child {
                Ok(child) => child,
                Err(error) => {
                    eprintln!("kori: could not start kori-update: {error}");
                    let _ = sender.unbounded_send(Message::Exit { code: None });
                    return;
                }
            };
            if let Some(stdout) = child.stdout.take() {
                read_lines(stdout, |line| {
                    let _ = sender.unbounded_send(Message::Line(line));
                });
            }
            let code = child.wait().ok().and_then(|status| status.code());
            let _ = sender.unbounded_send(Message::Exit { code });
        });
    if spawned.is_err() {
        eprintln!("kori: could not start the thread reading kori-update");
    }
    receiver
}

/// Calls `each` with every line of `stdout`, dropping one longer than
/// [`MAX_LINE`] whole rather than reading part of it as an event.
fn read_lines(stdout: impl Read, mut each: impl FnMut(String)) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut buffer = Vec::new();
        match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if buffer.last() != Some(&b'\n') && buffer.len() as u64 == MAX_LINE {
            eprintln!("kori: dropped a line from kori-update longer than {MAX_LINE} bytes");
            // Skip to the end of that line.
            let mut rest = Vec::new();
            loop {
                rest.clear();
                match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut rest) {
                    Ok(0) | Err(_) => return,
                    Ok(_) if rest.last() == Some(&b'\n') => break,
                    Ok(_) => {}
                }
            }
            continue;
        }
        let text = String::from_utf8_lossy(&buffer);
        each(text.trim_end_matches(['\n', '\r']).to_owned());
    }
}

/// The arguments the window hands the orchestrator: a contract between
/// releases, pinned by `kori-update`'s own parser test.
pub fn restart_arguments(window_pid: u32, apply: Option<&str>) -> Vec<String> {
    let mut words = vec![
        "restart".to_owned(),
        "--wait-pid".to_owned(),
        window_pid.to_string(),
    ];
    if let Some(version) = apply {
        words.extend(["--apply".to_owned(), version.to_owned()]);
    }
    words
}

/// Starts the orchestrator in a process group of its own, detached from the
/// window's stdio, so it outlives the window it is about to wait for. Returns
/// its process ID.
pub fn spawn_orchestrator(program: &Path, arguments: &[String]) -> std::io::Result<u32> {
    let child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(child.id())
}

/// Whether `stable` is a file other than the one this process runs.
///
/// Compared by device and inode, not by path: a package upgrade replaces
/// `/usr/bin/kori` with a new inode at the same path, and a tarball update
/// points `current` at another directory. `/proc/self/exe` names the inode
/// this process mapped even once its path has been replaced.
pub fn is_other_binary(running: &Path, stable: &Path) -> bool {
    match (std::fs::metadata(running), std::fs::metadata(stable)) {
        (Ok(running), Ok(stable)) => (running.dev(), running.ino()) != (stable.dev(), stable.ino()),
        // No stable binary at all says nothing about this one.
        _ => false,
    }
}

/// The restart outcome already shown, as the window recorded it.
pub fn seen_outcome(file: &Path) -> Option<u64> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// Records that the outcome recorded at `at` was shown.
pub fn mark_outcome_seen(file: &Path, at: u64) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = file.with_extension("new");
    std::fs::write(&temporary, format!("{at}\n"))?;
    std::fs::rename(temporary, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kori-app-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn a_tarball_window_runs_the_stable_updater_and_every_other_its_neighbor() {
        assert_eq!(
            stable_updater(Path::new("/h/.local/lib/kori/0.1.2/bin/kori")),
            Some(PathBuf::from("/h/.local/bin/kori-update"))
        );
        for exe in [
            "/usr/bin/kori",
            "/h/.local/bin/kori",
            "/src/kori/target/release/kori",
            "/h/.local/lib/kori/current-ish/bin/kori",
        ] {
            let exe = Path::new(exe);
            assert_eq!(
                stable_updater(exe),
                Some(exe.parent().unwrap().join("kori-update")),
                "{exe:?}"
            );
        }
    }

    #[test]
    fn a_missing_or_non_executable_updater_is_absent() {
        let dir = scratch("locate");
        let data = dir.join("kori-update");
        std::fs::write(&data, "not a program").unwrap();
        assert!(!is_executable(&data));
        assert!(!is_executable(&dir.join("missing")));
        assert!(is_executable(&script(&dir, "real", "exit 0")));
    }

    #[test]
    fn a_run_delivers_each_line_then_its_exit() {
        let dir = scratch("run");
        let program = script(
            &dir,
            "kori-update",
            r#"printf '{"schema":1,"event":"progress","percent":1}\n'
printf 'no newline at the end'
exit 3"#,
        );
        let messages: Vec<Message> =
            futures::executor::block_on(run(&program, &["download".into()]).collect());
        assert_eq!(
            messages,
            [
                Message::Line(r#"{"schema":1,"event":"progress","percent":1}"#.into()),
                Message::Line("no newline at the end".into()),
                Message::Exit { code: Some(3) },
            ]
        );
    }

    #[test]
    fn a_program_that_cannot_start_ends_with_no_line() {
        let messages: Vec<Message> =
            futures::executor::block_on(run(Path::new("/nonexistent/kori-update"), &[]).collect());
        assert_eq!(messages, [Message::Exit { code: None }]);
    }

    #[test]
    fn an_overlong_line_is_dropped_whole() {
        let mut long = vec![b'x'; MAX_LINE as usize + 10];
        long.extend_from_slice(b"\n{\"schema\":1,\"event\":\"busy\"}\n");
        let mut lines = Vec::new();
        read_lines(long.as_slice(), |line| lines.push(line));
        assert_eq!(lines, [r#"{"schema":1,"event":"busy"}"#]);
    }

    #[test]
    fn the_orchestrator_runs_in_its_own_process_group_with_the_pinned_arguments() {
        let dir = scratch("orchestrator");
        let record = dir.join("arguments");
        let program = script(
            &dir,
            "kori-update",
            &format!(
                "echo \"$@\" > '{}.tmp' && mv '{0}.tmp' '{0}'; sleep 5",
                record.display()
            ),
        );
        let arguments = restart_arguments(4242, Some("9.9.9"));
        assert_eq!(
            arguments,
            ["restart", "--wait-pid", "4242", "--apply", "9.9.9"]
        );
        assert_eq!(
            restart_arguments(4242, None),
            ["restart", "--wait-pid", "4242"]
        );
        let pid = spawn_orchestrator(&program, &arguments).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !record.exists() {
            assert!(std::time::Instant::now() < deadline, "never ran");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&record).unwrap().trim(),
            "restart --wait-pid 4242 --apply 9.9.9"
        );
        // Field 5 of /proc/<pid>/stat is the process group: its own.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let after_name = &stat[stat.rfind(')').unwrap() + 2..];
        let group: u32 = after_name.split(' ').nth(2).unwrap().parse().unwrap();
        // Only a group's leader has its own ID as its group: the window's
        // group, and a terminal's Ctrl+C or hangup sent to it, are not its.
        assert_eq!(group, pid);
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }

    #[test]
    fn another_binary_at_the_stable_path_is_told_apart_by_inode() {
        let dir = scratch("identity");
        let running = script(&dir, "kori", "exit 0");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&running, &link).unwrap();
        assert!(!is_other_binary(&running, &link));
        // Replaced at the same path, as a package upgrade does.
        let replacement = script(&dir, "kori.new", "exit 1");
        let held = std::fs::File::open(&running).unwrap();
        std::fs::rename(&replacement, &running).unwrap();
        let old = PathBuf::from(format!("/proc/self/fd/{}", {
            use std::os::fd::AsRawFd;
            held.as_raw_fd()
        }));
        assert!(is_other_binary(&old, &running));
        assert!(!is_other_binary(&running, &dir.join("absent")));
    }

    #[test]
    fn a_seen_outcome_survives_a_restart_of_the_window() {
        let dir = scratch("seen");
        let file = dir.join("state/kori/update-seen");
        assert_eq!(seen_outcome(&file), None);
        mark_outcome_seen(&file, 1_764_900_000).unwrap();
        assert_eq!(seen_outcome(&file), Some(1_764_900_000));
    }
}
