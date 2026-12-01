use std::{
    io::{self, PipeReader, PipeWriter},
    path::Path,
    process::{Child, Command, Stdio},
};

use gentle_core::manual_browser::launch_args;

pub(super) fn spawn(
    program: &Path,
    profile: &Path,
    url: &str,
) -> io::Result<(Child, PipeReader, PipeWriter)> {
    let (browser_read, app_write) = io::pipe()?;
    let (app_read, browser_write) = io::pipe()?;
    let mut command = pi_rpc::command(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = spawn_with_pipes(command, profile, url, browser_read, browser_write)?;
    Ok((child, app_read, app_write))
}

#[cfg(unix)]
fn spawn_with_pipes(
    mut command: Command,
    profile: &Path,
    url: &str,
    read: PipeReader,
    write: PipeWriter,
) -> io::Result<Child> {
    use std::{
        ffi::c_int,
        os::{
            fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd},
            unix::process::CommandExt,
        },
    };

    unsafe extern "C" {
        fn dup2(old: c_int, new: c_int) -> c_int;
    }

    // Preserve source descriptors regardless of whether std assigned 3 or 4
    // to either end. Cloning also keeps CLOEXEC on the original descriptors.
    fn source(fd: BorrowedFd<'_>, held: &mut Vec<OwnedFd>) -> io::Result<RawFd> {
        let mut raw = fd.as_raw_fd();
        while raw <= 4 {
            let dup = fd.try_clone_to_owned()?;
            raw = dup.as_raw_fd();
            held.push(dup);
        }
        Ok(raw)
    }
    use std::os::fd::AsFd;
    let mut held = Vec::new();
    let input = source(read.as_fd(), &mut held)?;
    let output = source(write.as_fd(), &mut held)?;
    command.args(launch_args(profile, url, None));
    // Only these two dup2 calls run in the child before exec. The sources
    // are distinct and neither aliases either destination.
    unsafe {
        command.pre_exec(move || {
            if dup2(input, 3) == -1 || dup2(output, 4) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

#[cfg(windows)]
fn spawn_with_pipes(
    mut command: Command,
    profile: &Path,
    url: &str,
    read: PipeReader,
    write: PipeWriter,
) -> io::Result<Child> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};

    let (read_handle, write_handle) = (read.as_raw_handle(), write.as_raw_handle());
    command.args(launch_args(
        profile,
        url,
        Some((read_handle as usize, write_handle as usize)),
    ));
    for handle in [read_handle, write_handle] {
        unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
            .map_err(|error| io::Error::other(error.to_string()))?;
    }
    command.spawn()
}
