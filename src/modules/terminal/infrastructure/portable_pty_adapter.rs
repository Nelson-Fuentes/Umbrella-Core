use std::{
    io,
    path::Path,
};
#[cfg(all(unix, not(target_os = "linux")))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(not(target_os = "linux"))]
use portable_pty::ChildKiller;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::super::domain::{Pty, PtyControl, PtyPort};

pub struct PortablePty;

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

struct Control {
    master: Box<dyn MasterPty + Send>,
    #[cfg(target_os = "linux")]
    identity: Option<crate::linux_process::ChildIdentity>,
    #[cfg(all(unix, not(target_os = "linux")))]
    killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    #[cfg(all(unix, not(target_os = "linux")))]
    exited: Arc<AtomicBool>,
    #[cfg(windows)]
    killer: Box<dyn ChildKiller + Send + Sync>,
}

impl PtyControl for Control {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.master
            .resize(size(cols, rows))
            .map_err(io::Error::other)
    }
    fn close(&mut self) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            if let Some(identity) = self.identity.take() {
                identity.terminate()?;
            }
            Ok(())
        }
        #[cfg(all(unix, not(target_os = "linux")))]
        {
            if self.exited.load(Ordering::Acquire) {
                self.killer = None;
                return Ok(());
            }
            if let Some(mut killer) = self.killer.take()
                && let Err(error) = killer.kill()
                && error.raw_os_error() != Some(libc::ESRCH)
            {
                return Err(error);
            }
            Ok(())
        }
        #[cfg(windows)]
        {
            self.killer.kill()
        }
    }
}

impl PortablePty {
    fn open_command(
        &self,
        mut shell: CommandBuilder,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> io::Result<(Pty, Option<u32>)> {
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(io::Error::other)?;
        let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let writer = pair.master.take_writer().map_err(io::Error::other)?;
        shell.cwd(cwd);
        shell.env("TERM", "xterm-256color");
        let mut child = pair.slave.spawn_command(shell).map_err(io::Error::other)?;
        let pid = child.process_id();
        #[cfg(target_os = "linux")]
        let identity = pid
            .map(crate::linux_process::ChildIdentity::from_pid)
            .transpose()?
            .flatten();
        #[cfg(all(unix, not(target_os = "linux")))]
        let killer = Some(child.clone_killer());
        #[cfg(windows)]
        let killer = child.clone_killer();
        #[cfg(all(unix, not(target_os = "linux")))]
        let exited = Arc::new(AtomicBool::new(false));
        #[cfg(all(unix, not(target_os = "linux")))]
        let exited_flag = exited.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            #[cfg(all(unix, not(target_os = "linux")))]
            exited_flag.store(true, Ordering::Release);
        });
        Ok((
            Pty {
                reader,
                writer,
                control: Box::new(Control {
                    master: pair.master,
                    #[cfg(target_os = "linux")]
                    identity,
                    #[cfg(all(unix, not(target_os = "linux")))]
                    killer,
                    #[cfg(all(unix, not(target_os = "linux")))]
                    exited,
                    #[cfg(windows)]
                    killer,
                }),
            },
            pid,
        ))
    }
}

impl PtyPort for PortablePty {
    fn open(&self, cwd: &Path, cols: u16, rows: u16) -> io::Result<Pty> {
        let (pty, _) = self.open_command(CommandBuilder::new_default_prog(), cwd, cols, rows)?;
        Ok(pty)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::Read;

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn close_succeeds_when_pty_child_is_reaped_elsewhere() {
        unsafe extern "C" {
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
        }
        let mut command = CommandBuilder::new("sh");
        command.args(["-c", "exit 0"]);
        let (mut pty, pid) = PortablePty
            .open_command(command, &std::env::temp_dir(), 80, 24)
            .unwrap();
        let pid = pid.unwrap() as i32;
        let mut status = 0;
        let waited = unsafe { waitpid(pid, &mut status, 0) };
        if waited != pid {
            assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ECHILD));
        }
        pty.control.close().unwrap();
        let mut output = Vec::new();
        pty.reader.read_to_end(&mut output).unwrap();
    }

    #[test]
    fn close_terminates_running_terminal_process() {
        let mut command = CommandBuilder::new("sleep");
        command.arg("60");
        let (mut pty, _) = PortablePty
            .open_command(command, &std::env::temp_dir(), 80, 24)
            .unwrap();
        pty.control.close().unwrap();
        drop(pty.control);
        let mut output = Vec::new();
        pty.reader.read_to_end(&mut output).unwrap();
    }
}
