//! Processes on the Mac and Linux: sessions, signals and the login shell's PATH.

use super::{SERVER_PID, logic, pid_file, run};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::Ordering;
use std::sync::{Once, OnceLock};
use std::time::Duration;

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn signal(sig: i32, handler: usize) -> usize;
    fn raise(sig: i32) -> i32;
    fn atexit(cb: extern "C" fn()) -> i32;
    fn setsid() -> i32;
}

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIG_DFL: usize = 0;

pub fn command(program: &str) -> Command {
    Command::new(program)
}

/// A session of its own, so an interactive login shell can't take over Mdow's terminal.
pub fn detach(command: &mut Command) {
    unsafe {
        command.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
}

/// Starts a process. A server left by a crash is found by its pid (`stop_orphan`).
pub fn spawn(command: &mut Command) -> std::io::Result<Child> {
    command.spawn()
}

/// Waits for a process to end by itself.
pub fn wait(child: &mut Child) -> std::io::Result<ExitStatus> {
    child.wait()
}

/// Ends an agent and waits for it.
pub fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Ends a process started with `detach`, which leads its own session, and what it started.
pub fn end_group(child: &mut Child) {
    unsafe { kill(-(child.id() as i32), 9) };
    end(child);
}

pub fn terminate(pid: i32) {
    unsafe { kill(pid, SIGTERM) };
}

pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The program called `name` in `dir`.
pub fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    Some(dir.join(name)).filter(|p| is_executable(p))
}

/// The user's login shell PATH, read once (in a few hundred milliseconds) and cached.
pub fn login_shell_path() -> Option<String> {
    static PATH: OnceLock<Option<String>> = OnceLock::new();
    PATH.get_or_init(|| {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let marker = logic::PATH_MARKER;
        let script = format!("printf '{marker}%s{marker}' \"$PATH\"");
        run(&shell, &["-l", "-i", "-c", &script], Duration::from_secs(4), None)
            .and_then(|out| logic::parse_shell_path(&out))
    })
    .clone()
}

/// The server's pid and the pid of the Mdow that started it (absent in older files).
fn recorded() -> Option<(i32, Option<i32>)> {
    let text = std::fs::read_to_string(pid_file()).ok()?;
    let mut pids = text.split_whitespace().map(|p| p.parse::<i32>().ok());
    Some((pids.next()??, pids.next().flatten()))
}

pub fn record(pid: i32) {
    let file = pid_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, format!("{pid} {}", std::process::id()));
}

pub fn clear(pid: i32) {
    if recorded().is_some_and(|r| r.0 == pid) {
        let _ = std::fs::remove_file(pid_file());
    }
}

/// Whether `ps -o ppid=,args=` shows Mdow's server living on without the Mdow (`owner`) that
/// started it: it has another parent now (launchd on the Mac, the user's systemd or pid 1 on
/// Linux) and is still `opencode serve` as Mdow runs it, so it can't be anything else.
fn is_orphan(ps: &str, owner: Option<i32>) -> bool {
    let Some((ppid, args)) = ps.trim().split_once(char::is_whitespace) else { return false };
    let Ok(ppid) = ppid.parse::<i32>() else { return false };
    let ours = args.contains("opencode") && args.contains(" serve --hostname=127.0.0.1 --port=0");
    ours && owner.map_or(ppid == 1, |owner| ppid != owner)
}

/// Stops a server recorded by an earlier Mdow that is still running without it.
pub fn stop_orphan() {
    let Some((pid, owner)) = recorded().filter(|r| r.0 > 1) else { return };
    let _ = std::fs::remove_file(pid_file());
    let Some(out) = run(
        "/bin/ps",
        &["-o", "ppid=,args=", "-p", &pid.to_string()],
        Duration::from_secs(2),
        None,
    ) else {
        return;
    };
    if is_orphan(&out, owner) {
        terminate(pid);
    }
}

extern "C" fn stop_at_exit() {
    let pid = SERVER_PID.load(Ordering::SeqCst);
    if pid > 0 {
        terminate(pid);
    }
}

extern "C" fn stop_on_signal(sig: i32) {
    stop_at_exit();
    unsafe {
        signal(sig, SIG_DFL);
        raise(sig);
    }
}

/// Stops the server when Mdow is told to end (SIGTERM, SIGINT, SIGHUP), then lets the signal end
/// Mdow as before. The `atexit` hook covers an orderly exit; a quit ends through Rune's fast exit,
/// which skips it, so `companion::stop_server` stops the server there.
pub fn install_cleanup() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        atexit(stop_at_exit);
        for sig in [SIGTERM, SIGINT, SIGHUP] {
            signal(sig, stop_on_signal as extern "C" fn(i32) as usize);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_orphan_is_a_server_whose_mdow_is_gone() {
        let npm =
            "/h/.mise/@opencode+cli@2.5.1/bin/opencode.exe serve --hostname=127.0.0.1 --port=0";
        // Linux hands an orphan to the user's systemd, not to pid 1.
        assert!(is_orphan(&format!("  1379 {npm}\n"), Some(4242)));
        assert!(!is_orphan(&format!("4242 {npm}"), Some(4242)));
        assert!(is_orphan("1 /usr/local/bin/opencode serve --hostname=127.0.0.1 --port=0", None));
        assert!(!is_orphan("1 /usr/local/bin/opencode", Some(4242)));
        assert!(!is_orphan("1379 /usr/bin/vim notes.md", Some(4242)));
        assert!(!is_orphan("", Some(4242)));
        if !crate::platform::MAC {
            assert!(!pid_file().starts_with(PathBuf::from(logic::home()).join("Library")));
        }
    }
}
