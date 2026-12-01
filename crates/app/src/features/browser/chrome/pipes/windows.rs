use std::{
    ffi::OsStr,
    io::{self, PipeReader, PipeWriter},
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::Path,
    process::ExitStatus,
};

use ::windows::{
    Win32::{
        Foundation::{
            HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::Threading::{
            CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTUPINFOEXW,
            TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
    core::{PCWSTR, PWSTR},
};

use super::launch_args;

pub fn launch(
    program: &Path,
    profile: &Path,
    url: &str,
    read: PipeReader,
    write: PipeWriter,
) -> io::Result<Child> {
    let handles = [HANDLE(read.as_raw_handle()), HANDLE(write.as_raw_handle())];
    let program_wide = nul_terminated(program.as_os_str())?;
    let cwd = pi_rpc::neutral_dir()
        .map(|dir| nul_terminated(dir.as_os_str()))
        .transpose()?;
    let args = launch_args(
        profile,
        url,
        Some((handles[0].0 as usize, handles[1].0 as usize)),
    );
    let mut command = Vec::new();
    for arg in std::iter::once(program.as_os_str()).chain(args.iter().map(|arg| arg.as_os_str())) {
        if !command.is_empty() {
            command.push(b' ' as u16);
        }
        quote_arg(arg, &mut command)?;
    }
    command.push(0);

    let mut size = 0;
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size) }
        .map_err(win_error)?;
    struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
    impl Drop for Attributes {
        fn drop(&mut self) {
            unsafe { DeleteProcThreadAttributeList(self.0) }
        }
    }
    let attrs = Attributes(list);
    unsafe {
        UpdateProcThreadAttribute(
            attrs.0,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            Some(handles.as_ptr().cast()),
            size_of_val(&handles),
            None,
            None,
        )
    }
    .map_err(win_error)?;

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attrs.0;
    let mut process = PROCESS_INFORMATION::default();
    let result = unsafe {
        (|| {
            for handle in handles {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
            }
            CreateProcessW(
                PCWSTR(program_wide.as_ptr()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                true,
                CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                None,
                PCWSTR(cwd.as_ref().map_or(std::ptr::null(), |cwd| cwd.as_ptr())),
                &startup.StartupInfo,
                &mut process,
            )
        })()
    };
    // Close both local ends immediately, even after partial setup or failure.
    drop(read);
    drop(write);
    result.map_err(win_error)?;
    unsafe {
        drop(OwnedHandle::from_raw_handle(process.hThread.0));
        Ok(Child(OwnedHandle::from_raw_handle(process.hProcess.0)))
    }
}

fn nul_terminated(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<_> = value.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in browser launch argument",
        ));
    }
    wide.push(0);
    Ok(wide)
}

fn quote_arg(value: &OsStr, command: &mut Vec<u16>) -> io::Result<()> {
    const SLASH: u16 = b'\\' as u16;
    const QUOTE: u16 = b'"' as u16;
    command.push(QUOTE);
    let mut slashes = 0;
    for ch in value.encode_wide() {
        if ch == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NUL in browser launch argument",
            ));
        }
        if ch == SLASH {
            slashes += 1;
        } else {
            command.extend(std::iter::repeat_n(
                SLASH,
                if ch == QUOTE {
                    2 * slashes + 1
                } else {
                    slashes
                },
            ));
            command.push(ch);
            slashes = 0;
        }
    }
    command.extend(std::iter::repeat_n(SLASH, 2 * slashes));
    command.push(QUOTE);
    Ok(())
}

fn win_error(error: ::windows::core::Error) -> io::Error {
    io::Error::other(error)
}

pub struct Child(OwnedHandle);

impl Child {
    fn reap(&self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        let handle = HANDLE(self.0.as_raw_handle());
        match unsafe { WaitForSingleObject(handle, timeout) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                unsafe { GetExitCodeProcess(handle, &mut code) }.map_err(win_error)?;
                Ok(Some(ExitStatus::from_raw(code)))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.reap(0)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.reap(INFINITE).map(Option::unwrap)
    }

    pub fn kill(&mut self) -> io::Result<()> {
        unsafe { TerminateProcess(HANDLE(self.0.as_raw_handle()), 1) }.map_err(win_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_quotes_msvcrt_arguments() {
        for (arg, expected) in [
            (
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                r#""C:\Program Files\Google\Chrome\Application\chrome.exe""#,
            ),
            (
                r"--user-data-dir=C:\Users\Manual Tester\profile\",
                r#""--user-data-dir=C:\Users\Manual Tester\profile\\""#,
            ),
            (
                r#"https://example.invalid/?q="x""#,
                r#""https://example.invalid/?q=\"x\"""#,
            ),
            ("", r#""""#),
        ] {
            let mut command = Vec::new();
            quote_arg(OsStr::new(arg), &mut command).unwrap();
            assert_eq!(String::from_utf16(&command).unwrap(), expected);
        }

        let err = quote_arg(OsStr::new("bad\0arg"), &mut Vec::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(err.to_string(), "NUL in browser launch argument");
    }
}
