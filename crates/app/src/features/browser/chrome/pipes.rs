use std::{
    io::{self, PipeReader, PipeWriter},
    path::Path,
};

use gentle_core::manual_browser::launch_args;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::{Child, launch};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::{Child, launch};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::{Child, launch};

pub(super) fn spawn(
    program: &Path,
    profile: &Path,
    url: &str,
) -> io::Result<(Child, PipeReader, PipeWriter)> {
    let (browser_read, app_write) = io::pipe()?;
    let (app_read, browser_write) = io::pipe()?;
    #[cfg(unix)]
    let child = spawn_with_pipes(
        program,
        &launch_args(profile, url, None),
        browser_read,
        browser_write,
    )?;
    #[cfg(windows)]
    let child = launch(program, profile, url, browser_read, browser_write)?;
    Ok((child, app_read, app_write))
}

#[cfg(unix)]
fn spawn_with_pipes(
    program: &Path,
    args: &[std::ffi::OsString],
    read: PipeReader,
    write: PipeWriter,
) -> io::Result<Child> {
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

    // Neither source can alias any destination, including stdio.
    fn source(fd: BorrowedFd<'_>, held: &mut Vec<OwnedFd>) -> io::Result<RawFd> {
        let mut raw = fd.as_raw_fd();
        while raw <= 4 {
            let dup = fd.try_clone_to_owned()?;
            raw = dup.as_raw_fd();
            held.push(dup);
        }
        Ok(raw)
    }
    let mut held = Vec::new();
    let input = source(read.as_fd(), &mut held)?;
    let output = source(write.as_fd(), &mut held)?;
    launch(program, args, input, output)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        ffi::OsString,
        io::Read,
        os::fd::{AsRawFd, FromRawFd, OwnedFd},
    };

    #[test]
    fn browser_child_inherits_only_its_pipes_and_stdio() {
        let (browser_read, app_write) = io::pipe().unwrap();
        let (mut app_read, browser_write) = io::pipe().unwrap();
        let file = std::fs::File::open("/dev/null").unwrap();
        // A descriptor that std::process does not normally close on exec.
        let unrelated = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 50) };
        assert!(unrelated >= 50);
        let unrelated = unsafe { OwnedFd::from_raw_fd(unrelated) };
        #[cfg(target_os = "macos")]
        let probe = format!("( : <&{} ) 2>/dev/null", unrelated.as_raw_fd());
        #[cfg(target_os = "linux")]
        let probe = format!("test -e /proc/self/fd/{}", unrelated.as_raw_fd());
        let script =
            format!("if {probe}; then printf leaked >&4; else printf private >&4; fi; : <&3");
        let args = [OsString::from("-c"), OsString::from(script)];
        let mut child =
            spawn_with_pipes(Path::new("/bin/sh"), &args, browser_read, browser_write).unwrap();
        drop(app_write);
        let mut reply = String::new();
        app_read.read_to_string(&mut reply).unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(reply, "private");
    }
}
