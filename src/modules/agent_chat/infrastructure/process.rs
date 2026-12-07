use std::{
    ffi::OsStr,
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    task::JoinHandle,
    time::{Instant, timeout, timeout_at},
};

const DRAIN_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug)]
pub enum Exit {
    Known(ExitStatus),
    ReapedElsewhere,
}

impl Exit {
    pub fn allows_protocol_result(self) -> bool {
        match self {
            Self::Known(status) => status.success(),
            Self::ReapedElsewhere => true,
        }
    }
}

fn exit_result(status: io::Result<ExitStatus>) -> io::Result<Exit> {
    match status {
        Ok(status) => Ok(Exit::Known(status)),
        #[cfg(unix)]
        Err(error) if error.raw_os_error() == Some(libc::ECHILD) => Ok(Exit::ReapedElsewhere),
        Err(error) => Err(error),
    }
}

pub struct Process {
    child: Child,
    exited: Option<(Exit, Instant)>,
    tree: ProcessTree,
    stdout: Lines<BufReader<ChildStdout>>,
    input: Option<JoinHandle<io::Result<()>>>,
    stdin: Option<ChildStdin>,
    stderr: JoinHandle<io::Result<String>>,
}

impl Process {
    pub fn spawn(
        executable: &OsStr,
        args: &[&str],
        cwd: &Path,
        prompt: String,
    ) -> io::Result<Self> {
        let mut process = Self::duplex(executable, args, cwd)?;
        let mut stdin = process.stdin.take().expect("piped stdin");
        process.input = Some(tokio::spawn(async move {
            stdin.write_all(prompt.as_bytes()).await?;
            stdin.shutdown().await
        }));
        Ok(process)
    }

    pub fn duplex(executable: &OsStr, args: &[&str], cwd: &Path) -> io::Result<Self> {
        let mut command = Command::new(executable);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(target_os = "linux")]
        let identity_socket = crate::linux_process::capture_identity(command.as_std_mut())?;
        let mut child = command.spawn()?;
        #[cfg(target_os = "linux")]
        let tree = ProcessTree(Some(crate::linux_process::ChildIdentity::receive(identity_socket)?));
        #[cfg(not(target_os = "linux"))]
        let tree = ProcessTree::attach(&child)?;
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
        let mut stderr = child.stderr.take().expect("piped stderr");
        let stderr = tokio::spawn(async move {
            let mut bytes = Vec::new();
            stderr.read_to_end(&mut bytes).await?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        });
        Ok(Self {
            child,
            exited: None,
            tree,
            stdout,
            input: None,
            stdin,
            stderr,
        })
    }

    pub async fn write_line(&mut self, line: &str) -> io::Result<()> {
        let stdin = self.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        let frame = format!("{line}\n");
        stdin.write_all(frame.as_bytes()).await
    }

    pub async fn next_line(&mut self) -> io::Result<Option<String>> {
        if self.exited.is_none() {
            tokio::select! {
                biased;
                status = self.child.wait() => self.record_exit(exit_result(status)?),
                line = self.stdout.next_line() => return line,
            }
        }
        let (_, deadline) = self.exited.expect("exit observed");
        // Pipes inherited by descendants need not close when the leader exits.
        match timeout_at(deadline, self.stdout.next_line()).await {
            Ok(line) => line,
            Err(_) => Ok(None),
        }
    }

    fn record_exit(&mut self, status: Exit) {
        #[cfg(all(unix, not(target_os = "linux")))]
        { self.tree.0 = None; }
        self.exited = Some((status, Instant::now() + DRAIN_TIMEOUT));
    }

    pub async fn finish(&mut self) -> io::Result<(Exit, String)> {
        if self.exited.is_none() {
            let status = exit_result(self.child.wait().await)?;
            self.record_exit(status);
        }
        let (status, deadline) = self.exited.expect("exit observed");
        let stderr = match timeout_at(deadline, &mut self.stderr).await {
            Ok(result) => result.map_err(io::Error::other)??,
            Err(_) => { self.stderr.abort(); String::new() }
        };
        // A CLI can reject the turn before reading stdin. Preserve its error.
        if let Some(mut input) = self.input.take() {
            match timeout_at(deadline, &mut input).await {
                Ok(result) => {
                    if let Err(error) = result.map_err(io::Error::other)?
                        && status.allows_protocol_result() && error.kind() != io::ErrorKind::BrokenPipe {
                        return Err(error);
                    }
                }
                Err(_) => input.abort(),
            }
        }
        Ok((status, stderr))
    }

    pub async fn stop(&mut self) -> io::Result<()> {
        if let Some(input) = &self.input {
            input.abort();
        }
        self.stdin.take();
        if self.exited.is_some() { return Ok(()); }
        #[cfg(all(unix, not(target_os = "linux")))]
        if self.observe_unix_exit()? { return Ok(()); }
        self.tree.terminate()?;
        let status = exit_result(timeout(Duration::from_secs(3), self.child.wait()).await?)?;
        self.record_exit(status);
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    fn observe_unix_exit(&mut self) -> io::Result<bool> {
        match self.child.try_wait() {
            Ok(None) => Ok(false),
            status => {
                let status = exit_result(status.map(|status| status.expect("exit observed")))?;
                self.record_exit(status);
                Ok(true)
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(all(unix, not(target_os = "linux")))]
        if self.observe_unix_exit().is_err() {
            self.tree.0 = None;
        }
        let _ = self.tree.terminate();
        if let Some(input) = &self.input {
            input.abort();
        }
        self.stderr.abort();
    }
}

#[cfg(target_os = "linux")]
struct ProcessTree(Option<crate::linux_process::ChildIdentity>);

#[cfg(target_os = "linux")]
impl ProcessTree {
    fn terminate(&mut self) -> io::Result<()> {
        self.0.take().map_or(Ok(()), |identity| identity.terminate())
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
struct ProcessTree(Option<i32>);

#[cfg(all(unix, not(target_os = "linux")))]
impl ProcessTree {
    fn attach(child: &Child) -> io::Result<Self> {
        child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(|id| Self(Some(id)))
            .ok_or_else(|| io::Error::other("process group unavailable"))
    }

    fn terminate(&mut self) -> io::Result<()> {
        unsafe extern "C" {
            fn kill(pid: std::ffi::c_int, signal: std::ffi::c_int) -> std::ffi::c_int;
        }
        if let Some(id) = self.0 {
            // Group was created by process_group(0). A negative PID targets it.
            if unsafe { kill(-id, 9) } != 0 {
                let error = io::Error::last_os_error();
                // ESRCH: no processes remain in the group.
                if error.raw_os_error() != Some(3) {
                    return Err(error);
                }
            }
            self.0 = None;
        }
        Ok(())
    }
}

#[cfg(windows)]
use windows::ProcessTree;

#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        io,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };
    use tokio::process::Child;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, exit_code: u32) -> i32;
    }

    pub(super) struct ProcessTree(Option<OwnedHandle>);

    impl ProcessTree {
        pub(super) fn attach(child: &Child) -> io::Result<Self> {
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("process unavailable"))?;
            // The unnamed job inherits no handles and the returned handle is owned.
            let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = unsafe { OwnedHandle::from_raw_handle(job) };
            if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(Some(job)))
        }

        pub(super) fn terminate(&mut self) -> io::Result<()> {
            if let Some(job) = &self.0 {
                if unsafe { TerminateJobObject(job.as_raw_handle(), 1) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                self.0 = None;
            }
            Ok(())
        }
    }

    impl Drop for ProcessTree {
        fn drop(&mut self) {
            let _ = self.terminate();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn another_waiter_can_reap_the_cli_before_tokio() {
        unsafe extern "C" {
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
        }
        let mut cli = Process::spawn(
            OsStr::new("printf"),
            &["%s\n", "resultado"],
            &std::env::temp_dir(),
            String::new(),
        )
        .unwrap();
        let pid = cli.child.id().unwrap() as i32;
        let mut status = 0;
        assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
        assert_eq!(cli.stdout.next_line().await.unwrap().as_deref(), Some("resultado"));
        assert!(matches!(cli.finish().await.unwrap().0, super::Exit::ReapedElsewhere));
    }

    #[tokio::test]
    async fn passes_stdin_literally_and_reads_complete_lines() {
        let prompt = "paraguas; $(exit 5)\nsegunda línea".to_owned();
        let mut cli =
            Process::spawn(OsStr::new("cat"), &[], &std::env::temp_dir(), prompt).unwrap();
        assert_eq!(
            cli.next_line().await.unwrap().as_deref(),
            Some("paraguas; $(exit 5)")
        );
        assert_eq!(
            cli.next_line().await.unwrap().as_deref(),
            Some("segunda línea")
        );
        assert_eq!(cli.next_line().await.unwrap(), None);
        assert!(cli.finish().await.unwrap().0.allows_protocol_result());
    }

    #[tokio::test]
    async fn stops_all_members_of_the_process_group_and_reaps_the_child() {
        let mut cli = Process::spawn(
            OsStr::new("sleep"),
            &["60"],
            &std::env::temp_dir(),
            String::new(),
        )
        .unwrap();
        let mut group_member = Command::new("sleep")
            .arg("60")
            .process_group(i32::try_from(cli.child.id().unwrap()).unwrap())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        cli.stop().await.unwrap();
        assert!(cli.child.id().is_none());
        assert_eq!(cli.next_line().await.unwrap(), None);
        let status = tokio::time::timeout(std::time::Duration::from_secs(2), group_member.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!status.success());
    }
}
