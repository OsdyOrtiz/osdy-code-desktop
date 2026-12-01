use std::{
    ffi::OsString,
    io,
    os::{fd::RawFd, unix::process::CommandExt},
    path::Path,
    process::{Command, Stdio},
};

pub use std::process::Child;

pub fn launch(program: &Path, args: &[OsString], input: RawFd, output: RawFd) -> io::Result<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let limit = limit.rlim_max.min(RawFd::MAX as libc::rlim_t) as RawFd;
    // A descriptor inherited from our parent can be above a lowered limit.
    // If we cannot enumerate those, only the kernel range operation is safe.
    let last = std::fs::read_dir("/proc/self/fd")
        .ok()
        .and_then(|mut entries| {
            entries.try_fold(limit, |last, entry| {
                let fd = entry.ok()?.file_name().to_str()?.parse::<RawFd>().ok()?;
                Some(last.max(fd))
            })
        });
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(input, 3) == -1 || libc::dup2(output, 4) == -1 {
                return Err(io::Error::last_os_error());
            }
            // Do not close std's private exec-error pipe before exec: marking
            // it CLOEXEC instead preserves spawn error reporting.
            if libc::syscall(
                libc::SYS_close_range,
                5u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) == -1
            {
                let last = last.ok_or_else(io::Error::last_os_error)?;
                for fd in 5..=last {
                    if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
                        let error = io::Error::last_os_error();
                        if error.raw_os_error() != Some(libc::EBADF) {
                            return Err(error);
                        }
                    }
                }
            }
            Ok(())
        });
    }
    cmd.spawn()
}
