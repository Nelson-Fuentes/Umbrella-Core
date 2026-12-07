//! Stable Linux process identities shared by CLI and PTY adapters.
use std::{
    io, mem,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    process::Command,
    ptr,
};

pub(crate) struct ChildIdentity(OwnedFd);

/// The child opens a pidfd for itself before exec. Looking up a PID after
/// spawn would race with a foreign waiter reaping a very short-lived child.
pub(crate) fn capture_identity(command: &mut Command) -> io::Result<UnixDatagram> {
    let (parent, child) = UnixDatagram::pair()?;
    parent.set_nonblocking(true)?;
    // Only async-signal-safe syscalls are used after fork.
    unsafe { command.pre_exec(move || send_self_pidfd(child.as_raw_fd())) };
    Ok(parent)
}

fn send_self_pidfd(socket: RawFd) -> io::Result<()> {
    let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::getpid(), 0) };
    if pidfd < 0 {
        return Err(io::Error::last_os_error());
    }
    let pidfd = pidfd as RawFd;
    let mut bytes = [0u8; 1];
    let mut iov = libc::iovec { iov_base: bytes.as_mut_ptr().cast(), iov_len: bytes.len() };
    let mut control = [0usize; 8]; // cmsghdr alignment, with space for one FD.
    let mut header: libc::msghdr = unsafe { mem::zeroed() };
    header.msg_iov = &mut iov;
    header.msg_iovlen = 1;
    header.msg_control = control.as_mut_ptr().cast();
    header.msg_controllen = unsafe { libc::CMSG_SPACE(mem::size_of::<RawFd>() as u32) } as usize;
    let result = unsafe {
        let ancillary = libc::CMSG_FIRSTHDR(&header);
        (*ancillary).cmsg_level = libc::SOL_SOCKET;
        (*ancillary).cmsg_type = libc::SCM_RIGHTS;
        (*ancillary).cmsg_len = libc::CMSG_LEN(mem::size_of::<RawFd>() as u32) as usize;
        ptr::write_unaligned(libc::CMSG_DATA(ancillary).cast(), pidfd);
        libc::sendmsg(socket, &header, libc::MSG_NOSIGNAL)
    };
    let error = (result != 1).then(io::Error::last_os_error);
    unsafe { libc::close(pidfd) };
    error.map_or(Ok(()), Err)
}

impl ChildIdentity {
    pub(crate) fn from_pid(pid: u32) -> io::Result<Option<Self>> {
        let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if pidfd >= 0 {
            return Ok(Some(Self(unsafe { OwnedFd::from_raw_fd(pidfd as RawFd) })));
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(None)
        } else {
            Err(error)
        }
    }

    pub(crate) fn receive(socket: UnixDatagram) -> io::Result<Self> {
        let mut byte = 0u8;
        let mut iov = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
        let mut control = [0usize; 8];
        let mut header: libc::msghdr = unsafe { mem::zeroed() };
        header.msg_iov = &mut iov;
        header.msg_iovlen = 1;
        header.msg_control = control.as_mut_ptr().cast();
        header.msg_controllen = mem::size_of_val(&control);
        loop {
            if unsafe { libc::recvmsg(socket.as_raw_fd(), &mut header, libc::MSG_CMSG_CLOEXEC) } >= 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted { return Err(error); }
        }
        let ancillary = unsafe { libc::CMSG_FIRSTHDR(&header) };
        let expected_len = unsafe { libc::CMSG_LEN(mem::size_of::<RawFd>() as u32) } as usize;
        if ancillary.is_null() || unsafe {
            (*ancillary).cmsg_level != libc::SOL_SOCKET || (*ancillary).cmsg_type != libc::SCM_RIGHTS
                || (*ancillary).cmsg_len != expected_len
        } {
            return Err(io::Error::other("missing process identity"));
        }
        let fd = unsafe { ptr::read_unaligned(libc::CMSG_DATA(ancillary).cast::<RawFd>()) };
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub(crate) fn terminate(&self) -> io::Result<()> {
        self.terminate_with_group_signal(true)
    }

    fn terminate_with_group_signal(&self, allow_pidfd_group: bool) -> io::Result<()> {
        if allow_pidfd_group {
            match self.signal(libc::PIDFD_SIGNAL_PROCESS_GROUP) {
                Ok(()) => return Ok(()),
                Err(error) if error.raw_os_error() == Some(libc::EINVAL) => {}
                Err(error) => return Err(error),
            }
        }
        // Fallback for Linux < 6.9: read the leader PID from pidfd's fdinfo while
        // the task is still present in the kernel table (Pid > 0) so the PID
        // cannot have been reused, verify it leads its process group, and kill
        // the entire process group before reaping.
        if let Some(pid) = self.live_pid()
            && unsafe { libc::getpgid(pid) } == pid
        {
            let result = unsafe { libc::kill(-pid, libc::SIGKILL) };
            if result != 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error);
                }
            }
        }
        self.signal(0)
    }

    fn live_pid(&self) -> Option<libc::pid_t> {
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", self.0.as_raw_fd())).ok()?;
        info.lines().find_map(|line| {
            let value = line.strip_prefix("Pid:")?.trim();
            let pid = value.parse::<libc::pid_t>().ok()?;
            (pid > 0).then_some(pid)
        })
    }

    fn signal(&self, flags: libc::c_uint) -> io::Result<()> {
        let result = unsafe {
            libc::syscall(libc::SYS_pidfd_send_signal, self.0.as_raw_fd(),
                libc::SIGKILL, ptr::null::<libc::siginfo_t>(), flags)
        };
        if result == 0 { return Ok(()); }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(error) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn fallback_terminates_entire_process_group_without_pidfd_group_flag() {
        let mut command = Command::new("sleep");
        command.arg("60");
        command.process_group(0);
        let socket = capture_identity(&mut command).unwrap();
        let mut child = command.spawn().unwrap();
        let identity = ChildIdentity::receive(socket).unwrap();

        let mut member_cmd = Command::new("sleep");
        member_cmd.arg("60").process_group(child.id() as i32);
        let mut group_member = member_cmd.spawn().unwrap();

        identity.terminate_with_group_signal(false).unwrap();
        let leader_status = child.wait().unwrap();
        let member_status = group_member.wait().unwrap();
        assert!(!leader_status.success());
        assert!(!member_status.success());
    }
}
