use std::{
    ffi::{CString, OsString},
    io,
    os::{
        fd::RawFd,
        unix::{ffi::OsStrExt, process::ExitStatusExt},
    },
    path::Path,
    process::ExitStatus,
    ptr,
};

use libc::*;

pub fn launch(program: &Path, args: &[OsString], input: RawFd, output: RawFd) -> io::Result<Child> {
    fn c_string(bytes: &[u8]) -> io::Result<CString> {
        CString::new(bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
    }

    let argv = std::iter::once(program.as_os_str())
        .chain(args.iter().map(OsString::as_os_str))
        .map(|arg| c_string(arg.as_bytes()))
        .collect::<io::Result<Vec<_>>>()?;
    // Snapshot through std rather than reading the process's mutable environ directly.
    let env = std::env::vars_os()
        .map(|(mut name, value)| {
            name.push("=");
            name.push(value);
            c_string(name.as_bytes())
        })
        .collect::<io::Result<Vec<_>>>()?;
    let pointers = |strings: &[CString]| -> Vec<_> {
        strings
            .iter()
            .map(|s| s.as_ptr() as *mut c_char)
            .chain(std::iter::once(ptr::null_mut()))
            .collect()
    };
    let argv = pointers(&argv);
    let env = pointers(&env);
    let mut actions: posix_spawn_file_actions_t = ptr::null_mut();
    let mut attrs: posix_spawnattr_t = ptr::null_mut();
    let mut pid = 0;

    fn check(code: c_int) -> io::Result<()> {
        if code == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code))
        }
    }

    unsafe {
        check(posix_spawn_file_actions_init(&mut actions))?;
        let result = (|| {
            check(posix_spawn_file_actions_addopen(
                &mut actions,
                0,
                c"/dev/null".as_ptr(),
                O_RDWR,
                0,
            ))?;
            for (old, new) in [(0, 1), (0, 2), (input, 3), (output, 4)] {
                check(posix_spawn_file_actions_adddup2(&mut actions, old, new))?;
            }
            check(posix_spawnattr_init(&mut attrs))?;
            let result = (|| {
                let mut defaults = 0;
                check(sigemptyset(&mut defaults))?;
                check(sigaddset(&mut defaults, SIGPIPE))?;
                check(posix_spawnattr_setsigdefault(&mut attrs, &defaults))?;
                check(posix_spawnattr_setflags(
                    &mut attrs,
                    (POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGDEF) as c_short,
                ))?;
                check(posix_spawn(
                    &mut pid,
                    argv[0],
                    &actions,
                    &attrs,
                    argv.as_ptr(),
                    env.as_ptr(),
                ))
            })();
            posix_spawnattr_destroy(&mut attrs);
            result
        })();
        posix_spawn_file_actions_destroy(&mut actions);
        result?;
    }
    Ok(Child(pid))
}

pub struct Child(pid_t);

impl Child {
    fn reap(&mut self, flags: c_int) -> io::Result<Option<ExitStatus>> {
        loop {
            let mut status = 0;
            match unsafe { waitpid(self.0, &mut status, flags) } {
                0 => return Ok(None),
                -1 => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
                _ => return Ok(Some(ExitStatus::from_raw(status))),
            }
        }
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.reap(WNOHANG)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.reap(0).map(Option::unwrap)
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if unsafe { kill(self.0, SIGKILL) } == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
