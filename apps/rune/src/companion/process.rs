//! Finding `opencode` and running Mdow's private `opencode serve`.
//!
//! A Mac app launched from Finder gets a minimal PATH, so the login shell's PATH is asked for as
//! well as the usual install folders. Mdow owns its server instead of borrowing the user's
//! background service, so it controls the credentials and the server's lifetime matches the
//! app's: it is stopped on quit (`stop_server_process`, from Rune's fast exit), on SIGTERM, SIGINT
//! and SIGHUP, and an orphan left by a crash is stopped the next time one starts. On Windows the
//! system ends it with Mdow (`windows.rs`).

use super::logic;
use super::types::{Availability, RuntimeStatus};
use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
use windows as sys;

pub use sys::command;
pub use sys::install_cleanup;
pub(super) use sys::{end, is_executable, program_in, spawn, wait};

pub struct Resolved {
    pub path: String,
    pub version: String,
}

pub fn search_directories() -> Vec<String> {
    logic::search_directories(
        std::env::var("PATH").ok().as_deref(),
        &logic::home(),
        sys::login_shell_path().as_deref(),
    )
}

/// PATH for the server process, so OpenCode can find git and its own helpers.
pub fn environment_path() -> String {
    std::env::join_paths(search_directories())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn find() -> Option<String> {
    search_directories()
        .into_iter()
        .find_map(|d| program_in(Path::new(&d), "opencode"))
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn detect() -> (RuntimeStatus, Option<Resolved>) {
    let Some(path) = find() else {
        return (
            RuntimeStatus::new(
                Availability::Missing,
                None,
                Some(
                    "Install OpenCode 2 from opencode.ai, sign in to a provider, then try again."
                        .into(),
                ),
            ),
            None,
        );
    };
    let output = run(&path, &["--version"], Duration::from_secs(5), Some(&environment_path()));
    let Some(version) = output.and_then(|o| logic::parse_version(&o)) else {
        return (
            RuntimeStatus::new(
                Availability::Failed,
                None,
                Some(format!("Couldn’t check the OpenCode version at {path}.")),
            ),
            None,
        );
    };
    if !logic::is_supported_version(&version) {
        let detail = format!(
            "Mdow needs OpenCode {} or newer. Run `opencode upgrade`.",
            logic::MINIMUM_MAJOR_VERSION
        );
        return (RuntimeStatus::new(Availability::Outdated, Some(version), Some(detail)), None);
    }
    (
        RuntimeStatus::new(Availability::Available, Some(version.clone()), None),
        Some(Resolved { path, version }),
    )
}

/// Runs a short command and returns its standard output, or None if it failed or timed out.
pub fn run(
    executable: &str,
    args: &[&str],
    timeout: Duration,
    path: Option<&str>,
) -> Option<String> {
    let mut command = command(executable);
    command.args(args).stderr(Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let deadline = Instant::now() + timeout;
    let done = output(&mut command, None, u64::MAX, || Instant::now() < deadline).ok()??;
    done.success.then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

/// What a command that ended by itself left.
pub struct Output {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `command` with `input`, keeping up to `limit` bytes of what it prints. Ends it, and returns
/// None, once `wanted` no longer holds; None too if what it printed doesn't end when it does.
pub fn output(
    command: &mut Command,
    input: Option<Vec<u8>>,
    limit: u64,
    wanted: impl Fn() -> bool,
) -> std::io::Result<Option<Output>> {
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    command.stdout(Stdio::piped());
    sys::detach(command);
    let mut child = spawn(command)?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    // The output arrives on a channel rather than through `join`: a background process the
    // shell started can hold the pipe open long after the shell is gone.
    fn read(pipe: Option<impl Read + Send + 'static>, limit: u64) -> mpsc::Receiver<Vec<u8>> {
        let (sent, output) = mpsc::channel();
        if let Some(pipe) = pipe {
            std::thread::spawn(move || {
                let mut out = Vec::new();
                let _ = pipe.take(limit).read_to_end(&mut out);
                let _ = sent.send(out);
            });
        }
        output
    }
    let stdout = read(child.stdout.take(), limit);
    let stderr = read(child.stderr.take(), limit);
    let status = loop {
        match child.try_wait() {
            Ok(Some(_)) => break wait(&mut child)?,
            Ok(None) if wanted() => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                sys::end_group(&mut child);
                return Ok(None);
            }
        }
    };
    let rest = Duration::from_millis(500);
    let Ok(stdout) = stdout.recv_timeout(rest) else { return Ok(None) };
    Ok(Some(Output {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr: stderr.recv_timeout(rest).unwrap_or_default(),
    }))
}

/// The running server's pid, for stopping it from a signal handler or at exit.
static SERVER_PID: AtomicI32 = AtomicI32::new(0);
static NEXT_SERVER: AtomicU64 = AtomicU64::new(1);

/// A private `opencode serve` bound to loopback on a free port.
pub struct Server {
    pub id: u64,
    pub url: String,
    /// Basic auth password, generated per launch and never written to disk.
    pub password: String,
    pid: i32,
    exited: Arc<AtomicBool>,
}

impl Server {
    pub fn is_running(&self) -> bool {
        !self.exited.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        if self.is_running() {
            sys::terminate(self.pid);
        }
    }

    /// Starts the server and waits (up to 20 seconds) for it to say where it listens.
    /// `on_exit` runs once with the server's id when the process ends, whether stopped or
    /// crashed.
    pub fn start(
        binary: &str,
        on_exit: impl FnOnce(u64) + Send + 'static,
    ) -> Result<Server, String> {
        sys::stop_orphan();
        let password = logic::make_password().map_err(|e| e.to_string())?;
        let mut command = command(binary);
        command
            .args(["serve", "--hostname=127.0.0.1", "--port=0"])
            .env("PATH", environment_path())
            .env("OPENCODE_SERVER_PASSWORD", &password)
            // It comes first where both are set, and the user's own server may have set it.
            .env("OPENCODE_PASSWORD", &password)
            .current_dir(logic::home())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn(&mut command).map_err(|e| format!("Couldn’t start OpenCode: {e}"))?;
        let pid = child.id() as i32;
        SERVER_PID.store(pid, Ordering::SeqCst);
        sys::record(pid);

        let output = Arc::new(Mutex::new(String::new()));
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        // Keep draining both pipes after start-up so the server never blocks on a full buffer.
        let mut drains = Vec::new();
        for pipe in [
            child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
            child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let output = output.clone();
            let tx = tx.clone();
            drains.push(std::thread::spawn(move || drain(pipe, &output, &tx)));
        }
        let exited = Arc::new(AtomicBool::new(false));
        let id = NEXT_SERVER.fetch_add(1, Ordering::Relaxed);
        {
            let exited = exited.clone();
            let output = output.clone();
            std::thread::spawn(move || {
                let status = wait(&mut child);
                exited.store(true, Ordering::SeqCst);
                let _ = SERVER_PID.compare_exchange(pid, 0, Ordering::SeqCst, Ordering::SeqCst);
                sys::clear(pid);
                // Let the pipes deliver the last words.
                let until = Instant::now() + Duration::from_millis(300);
                while Instant::now() < until && drains.iter().any(|d| !d.is_finished()) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                let text = output.lock().unwrap().clone();
                let lines: Vec<&str> = text.trim().lines().collect();
                let detail = lines[lines.len().saturating_sub(3)..].join("\n");
                let _ = tx.send(Err(if detail.is_empty() {
                    format!("OpenCode stopped (code {code}).")
                } else {
                    format!("OpenCode stopped (code {code}): {detail}")
                }));
                on_exit(id);
            });
        }
        match rx.recv_timeout(Duration::from_secs(20)) {
            Ok(Ok(url)) => Ok(Server { id, url, password, pid, exited }),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                if !exited.load(Ordering::SeqCst) {
                    sys::terminate(pid);
                }
                Err("OpenCode took longer than 20 seconds to start.".into())
            }
        }
    }
}

fn drain(
    mut pipe: Box<dyn Read + Send>,
    output: &Mutex<String>,
    tx: &mpsc::Sender<Result<String, String>>,
) {
    let mut buf = [0u8; 4096];
    let mut found = false;
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                let mut out = output.lock().unwrap();
                out.push_str(&String::from_utf8_lossy(&buf[..n]));
                if out.len() > 8_000 {
                    let mut cut = out.len() - 8_000;
                    while !out.is_char_boundary(cut) {
                        cut += 1;
                    }
                    out.drain(..cut);
                }
                if !found && let Some(url) = logic::parse_listening_url(&out) {
                    found = true;
                    let _ = tx.send(Ok(url));
                }
            }
        }
    }
}

// MARK: Cleanup

/// Caches on the Mac, the XDG cache folder on Linux.
#[cfg(unix)]
fn pid_file() -> PathBuf {
    let home = PathBuf::from(logic::home());
    let dir = if crate::platform::MAC {
        home.join("Library/Caches/com.zain.mdow")
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(".cache"))
            .join("mdow")
    };
    dir.join("opencode-server.pid")
}

/// Ends the server, whether it is running or still starting.
pub fn stop_server_process() {
    let pid = SERVER_PID.load(Ordering::SeqCst);
    if pid > 0 {
        sys::terminate(pid);
    }
}
