//! A best-effort OS display/idle inhibitor, released when dropped.
//! Acquire and drop on the GPUI thread: Windows' request is thread-local.

pub use imp::Inhibitor;

#[cfg(target_os = "macos")]
mod imp {
    use core_foundation::base::TCFType as _;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            level: u32,
            reason: CFStringRef,
            assertion_id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    }

    const ASSERTION_LEVEL_ON: u32 = 255;

    pub struct Inhibitor(u32);

    impl Inhibitor {
        pub fn acquire() -> Option<Self> {
            let kind = CFString::new("PreventUserIdleDisplaySleep");
            let reason = CFString::new("Osdy Code Desktop: agents are working");
            let mut id = 0;
            // SAFETY: the strings live through the call and `id` is writable.
            let result = unsafe {
                IOPMAssertionCreateWithName(
                    kind.as_concrete_TypeRef(),
                    ASSERTION_LEVEL_ON,
                    reason.as_concrete_TypeRef(),
                    &mut id,
                )
            };
            if result == 0 { Some(Self(id)) } else { None }
        }
    }

    impl Drop for Inhibitor {
        fn drop(&mut self) {
            // SAFETY: this is the assertion ID from a successful acquisition.
            unsafe { IOPMAssertionRelease(self.0) };
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::Cell;
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    // The bridge and chat activity own independent guards, but Windows
    // keeps only one execution state per thread.
    thread_local! {
        static HELD: Cell<usize> = const { Cell::new(0) };
    }

    // Keep acquisition and release on the same thread, even if used elsewhere.
    pub struct Inhibitor(std::marker::PhantomData<std::rc::Rc<()>>);

    impl Inhibitor {
        pub fn acquire() -> Option<Self> {
            HELD.with(|held| {
                if held.get() == 0 {
                    // SAFETY: documented flags; no pointers or borrowed data.
                    let previous = unsafe {
                        SetThreadExecutionState(
                            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                        )
                    };
                    if previous.0 == 0 {
                        return None;
                    }
                }
                held.set(held.get() + 1);
                Some(Self(std::marker::PhantomData))
            })
        }
    }

    impl Drop for Inhibitor {
        fn drop(&mut self) {
            HELD.with(|held| {
                let remaining = held.get() - 1;
                held.set(remaining);
                if remaining == 0 {
                    // SAFETY: documented reset flag, on the same thread as acquire.
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                }
            });
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};

    pub struct Inhibitor(Child);

    impl Inhibitor {
        pub fn acquire() -> Option<Self> {
            // tail exits if the app dies before Drop can run. A separate
            // process group lets release stop both the wrapper and tail.
            Command::new("systemd-inhibit")
                .args([
                    "--what=idle:sleep",
                    "--who=Osdy Code Desktop",
                    "--why=Agents are working",
                    "--mode=block",
                    "tail",
                    &format!("--pid={}", std::process::id()),
                    "-f",
                    "/dev/null",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .ok()
                .map(Self)
        }
    }

    impl Drop for Inhibitor {
        fn drop(&mut self) {
            // SAFETY: we own this dedicated group and have not reaped its leader.
            unsafe { libc::killpg(self.0.id() as libc::pid_t, libc::SIGKILL) };
            let _ = self.0.wait();
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod imp {
    pub struct Inhibitor;

    impl Inhibitor {
        pub fn acquire() -> Option<Self> {
            None
        }
    }
}
