//! Processes on Windows. An agent runs in a job object of its own: ending the job ends the agent
//! and whatever it started (npm's `codex.cmd` is a `cmd.exe` around the real program), and
//! Windows ends the job itself when Mdow goes, however it goes. So there are no orphans to look
//! for, and nothing to do at exit.

use std::collections::HashMap;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::{ChildExt, CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::{LazyLock, Mutex};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread};

/// A job whose processes end when its last handle, this one, closes.
struct Job(HANDLE);

// SAFETY: a job handle can be used and closed from any thread.
unsafe impl Send for Job {}

impl Job {
    fn holding(child: &Child) -> std::io::Result<Job> {
        // SAFETY: the limits are a plain struct of the size passed, and `child` keeps its process
        // handle open across the call.
        unsafe {
            let job = Job(CreateJobObjectW(std::ptr::null(), std::ptr::null()));
            if job.0 == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let held = SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ) != 0
                && AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) != 0;
            if held { Ok(job) } else { Err(std::io::Error::last_os_error()) }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: the handle is this job's own, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The job of each process Mdow started, by pid.
static JOBS: LazyLock<Mutex<HashMap<u32, Job>>> = LazyLock::new(Default::default);

fn release(pid: u32) {
    let job = JOBS.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
    drop(job);
}

/// Mdow has no console, so a console program would open one of its own.
pub fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

pub fn detach(_: &mut Command) {}

/// Starts a process tied to Mdow, with all it starts. It waits, suspended, until it is in its job:
/// what a process started before then would stay out of the job and outlive Mdow.
pub fn spawn(command: &mut Command) -> std::io::Result<Child> {
    let mut child = command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED).spawn()?;
    let started = Job::holding(&child).and_then(|job| {
        // SAFETY: `child` keeps its main thread's handle open across the call.
        let resumed = unsafe { ResumeThread(child.main_thread_handle().as_raw_handle() as HANDLE) };
        if resumed == u32::MAX { Err(std::io::Error::last_os_error()) } else { Ok(job) }
    });
    match started {
        Ok(job) => {
            JOBS.lock().unwrap_or_else(|e| e.into_inner()).insert(child.id(), job);
            Ok(child)
        }
        Err(e) => {
            end(&mut child);
            Err(e)
        }
    }
}

/// Waits for a process to end by itself, then ends whatever it left running.
pub fn wait(child: &mut Child) -> std::io::Result<ExitStatus> {
    let status = child.wait();
    release(child.id());
    status
}

pub fn end(child: &mut Child) {
    release(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

pub fn end_group(child: &mut Child) {
    end(child);
}

pub fn terminate(pid: i32) {
    release(pid as u32);
}

/// What Windows runs by name and an agent installs as: the program itself, or npm's wrapper.
const RUNS: [&str; 3] = ["exe", "cmd", "bat"];

pub fn is_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RUNS.iter().any(|r| e.eq_ignore_ascii_case(r)))
        && path.is_file()
}

/// The program called `name` in `dir`: npm leaves a shell script called `codex` beside
/// `codex.cmd`, so only names Windows can run count.
pub fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    std::iter::once(dir.join(name))
        .chain(RUNS.iter().map(|ext| dir.join(format!("{name}.{ext}"))))
        .find(|p| is_executable(p))
}

/// Windows gives an app the user's whole PATH, however it is started.
pub fn login_shell_path() -> Option<String> {
    None
}

pub fn record(_: i32) {}

pub fn clear(pid: i32) {
    release(pid as u32);
}

pub fn stop_orphan() {}

pub fn install_cleanup() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    #[test]
    fn programs_are_found_by_the_names_windows_runs() {
        let dir = crate::tests::TempDir::new("programs");
        for name in ["codex", "codex.cmd", "claude.exe", "notes.md"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(program_in(&dir, "codex"), Some(dir.join("codex.cmd")));
        assert_eq!(program_in(&dir, "claude"), Some(dir.join("claude.exe")));
        assert_eq!(program_in(&dir, "claude.exe"), Some(dir.join("claude.exe")));
        assert_eq!(program_in(&dir, "notes.md"), None);
        assert_eq!(program_in(&dir, "opencode"), None);
    }

    /// Ending `cmd.exe` alone would leave the program it wraps running.
    #[test]
    fn ending_an_agent_ends_what_it_started() {
        let mut child = spawn(
            command("cmd.exe")
                .args(["/d", "/c", "ping -n 60 127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped()),
        )
        .unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut first = [0u8; 1];
        std::io::Read::read_exact(&mut out, &mut first).unwrap();
        let began = Instant::now();
        end(&mut child);
        // The pipe closes only once every process that holds it is gone.
        std::io::Read::read_to_end(&mut out, &mut Vec::new()).unwrap();
        assert!(began.elapsed() < Duration::from_secs(20));
        assert!(!JOBS.lock().unwrap().contains_key(&child.id()));
    }

    #[test]
    fn a_process_that_ends_by_itself_takes_what_it_left_and_its_job() {
        let mut child = spawn(
            command("cmd.exe")
                .args(["/d", "/c", "start /b ping -n 60 127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped()),
        )
        .unwrap();
        let mut out = child.stdout.take().unwrap();
        let began = Instant::now();
        assert!(wait(&mut child).unwrap().success());
        std::io::Read::read_to_end(&mut out, &mut Vec::new()).unwrap();
        assert!(began.elapsed() < Duration::from_secs(20));
        assert!(!JOBS.lock().unwrap().contains_key(&child.id()));
    }
}
