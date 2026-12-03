//! Owns the one Codex generation job and hands its validated package to Pets.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gentle_core::pet_hatch::{self, Event, Request};
use gentle_core::pets::{PetPackage, PetSource, SpriteVersion, import_package, load_package};
use gpui_kit::{App, Global};

use super as pets;
use crate::shared::{data_dir, i18n::t};

#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Running {
        status: Progress,
        started: std::time::Instant,
    },
    Done {
        name: String,
    },
    Failed {
        message: String,
    },
    Cancelled,
}

pub enum Progress {
    Starting,
    Working,
    Status(String),
    Cancelling,
    Importing,
}

#[derive(Default)]
pub struct Hatch {
    state: State,
    control: Option<Arc<Mutex<Process>>>,
}

impl Global for Hatch {}

#[derive(Default)]
struct Process {
    cancelled: bool,
    child: Option<Child>,
}

impl Process {
    fn cancel(&mut self) -> std::io::Result<()> {
        if let Some(child) = &mut self.child {
            child.kill()?;
        }
        self.cancelled = true;
        Ok(())
    }
}

#[derive(Debug)]
struct Failure {
    label: &'static str,
    detail: String,
}

impl Failure {
    fn new(label: &'static str, detail: impl ToString) -> Self {
        Self {
            label,
            detail: detail.to_string(),
        }
    }

    fn state(self) -> State {
        let label = t(self.label);
        let message = if self.detail.is_empty() {
            label.to_owned()
        } else {
            format!("{label}: {}", self.detail)
        };
        State::Failed { message }
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Hatch::default());
    cx.on_app_quit(|cx| {
        cancel(cx);
        async {}
    })
    .detach();
}

pub fn state(cx: &App) -> &State {
    cx.try_global::<Hatch>()
        .map_or(&State::Idle, |hatch| &hatch.state)
}

pub fn start(request: Request, cx: &mut App) {
    if matches!(state(cx), State::Running { .. }) {
        return;
    }
    if !cx.has_global::<Hatch>() {
        init(cx);
    }
    let (Some(data_dir), Some(dest)) = (data_dir::app(), pets::imported_dir()) else {
        cx.global_mut::<Hatch>().state = Failure::new("no app data folder", "").state();
        return;
    };
    let control = Arc::new(Mutex::new(Process::default()));
    let started = std::time::Instant::now();
    *cx.global_mut::<Hatch>() = Hatch {
        state: State::Running {
            status: Progress::Starting,
            started,
        },
        control: Some(control.clone()),
    };
    let (tx, rx) = async_channel::bounded(32);
    let (done, result) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new()
        .name("pet-hatch".into())
        .spawn(move || {
            let result = generate(request, &data_dir, &control, tx.clone());
            let _ = done.try_send(result);
            tx.close();
        })
    {
        *cx.global_mut::<Hatch>() = Hatch {
            state: Failure::new("Could not start pet creation", error).state(),
            control: None,
        };
        return;
    }
    cx.spawn(async move |cx| {
        while let Ok(progress) = rx.recv().await {
            cx.update(|cx| {
                let hatch = cx.global_mut::<Hatch>();
                if let State::Running { status, .. } = &mut hatch.state
                    && !matches!(status, Progress::Cancelling)
                    && (!matches!(progress, Progress::Working)
                        || !matches!(status, Progress::Status(_)))
                {
                    *status = progress;
                }
            });
        }
        let result = result
            .recv()
            .await
            .unwrap_or_else(|error| Err(Failure::new("Could not finish pet creation", error)));
        let cancelled = cx.update(|cx| {
            let hatch = cx.global_mut::<Hatch>();
            hatch.control = None;
            matches!(
                hatch.state,
                State::Running {
                    status: Progress::Cancelling,
                    ..
                }
            )
        });
        let run_dir = match (cancelled, result) {
            (true, _) | (_, Ok(None)) => {
                cx.update(|cx| cx.global_mut::<Hatch>().state = State::Cancelled);
                return;
            }
            (_, Err(error)) => {
                cx.update(|cx| cx.global_mut::<Hatch>().state = error.state());
                return;
            }
            (_, Ok(Some(path))) => path,
        };
        cx.update(|cx| {
            cx.global_mut::<Hatch>().state = State::Running {
                status: Progress::Importing,
                started,
            }
        });
        let result = cx
            .background_executor()
            .spawn(async move { import_generated(&run_dir, &dest) })
            .await;
        cx.update(|cx| {
            let state = match result {
                Ok(package) => {
                    let mut settings = pets::settings(cx).clone();
                    settings.enabled = true;
                    settings.pet = Some(package.manifest.id);
                    pets::set(settings, cx);
                    pets::rescan(cx);
                    State::Done {
                        name: package.manifest.display_name,
                    }
                }
                Err(error) => error.state(),
            };
            cx.global_mut::<Hatch>().state = state;
        });
    })
    .detach();
}

pub fn cancel(cx: &mut App) {
    let result = cx
        .try_global::<Hatch>()
        .and_then(|hatch| hatch.control.as_ref())
        .map(|control| control.lock().unwrap().cancel());
    match result {
        Some(Ok(())) => {
            if let State::Running { status, .. } = &mut cx.global_mut::<Hatch>().state {
                *status = Progress::Cancelling;
            }
        }
        Some(Err(error)) => {
            if let State::Running { status, .. } = &mut cx.global_mut::<Hatch>().state {
                *status =
                    Progress::Status(format!("{}: {error}", t("Could not cancel pet creation")));
            }
        }
        None => {}
    }
}

fn generate(
    request: Request,
    data_dir: &Path,
    control: &Mutex<Process>,
    progress: async_channel::Sender<Progress>,
) -> Result<Option<PathBuf>, Failure> {
    let binary =
        pi_rpc::find_program("codex").ok_or_else(|| Failure::new("Codex CLI not found", ""))?;
    let run_dir = create_run_dir(&request, data_dir)
        .map_err(|error| Failure::new("Could not create the pet run folder", error))?;
    if let Some((image, name)) = request.image().zip(request.staged_image_name()) {
        let failed =
            |error: std::io::Error| Failure::new("Could not copy the reference image", error);
        if !std::fs::metadata(image).map_err(failed)?.is_file() {
            return Err(Failure::new(
                "The reference image must be a regular file",
                "",
            ));
        }
        std::fs::copy(image, run_dir.join(name)).map_err(failed)?;
    }
    let argv = request.argv(&binary, &run_dir);
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(&run_dir)
        .env("PATH", pi_rpc::child_path())
        .env("TMPDIR", &run_dir)
        .env("TMP", &run_dir)
        .env("TEMP", &run_dir);
    if run(&mut command, control, progress)? {
        Ok(Some(run_dir))
    } else {
        Ok(None)
    }
}

fn create_run_dir(request: &Request, data_dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(data_dir.join("pet-runs"))?;
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    for stamp in start.. {
        let candidate = request.run_dir(data_dir, stamp);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return dunce::canonicalize(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!("the run folder timestamp fits in u128")
}

/// The two pipes are drained concurrently. Cancellation reaps the CLI without
/// waiting for pipe EOF (a child of Codex may still hold a pipe open).
fn run(
    command: &mut Command,
    control: &Mutex<Process>,
    progress: async_channel::Sender<Progress>,
) -> Result<bool, Failure> {
    let failed = |detail: String| Failure::new("Codex could not create the pet", detail);
    let (stdout, stderr) = {
        let mut process = control.lock().unwrap();
        if process.cancelled {
            return Ok(false);
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Failure::new("Could not start the Codex CLI", error))?;
        let pipes = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        process.child = Some(child);
        pipes
    };
    let (out, events) = std::sync::mpsc::channel();
    let (err, tail) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = out.send(read_events(stdout, progress));
    });
    std::thread::spawn(move || {
        let _ = err.send(read_stderr(stderr));
    });
    let status = loop {
        {
            let mut process = control.lock().unwrap();
            let child = process.child.as_mut().unwrap();
            let status = child.try_wait();
            if !matches!(status, Ok(None)) {
                process.child = None;
                if process.cancelled {
                    return Ok(false);
                }
                break status.map_err(|error| failed(error.to_string()))?.unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // A descendant may hold the pipe open even after the CLI exits.
    let pipe_grace = Duration::from_secs(3);
    let (turn_error, last_error) = events
        .recv_timeout(pipe_grace)
        .map_err(|error| Failure::new("Could not finish reading Codex output", error))?
        .map_err(|error| failed(error.to_string()))?;
    let tail = if status.success() && turn_error.is_none() {
        return Ok(true);
    } else {
        tail.recv_timeout(pipe_grace).unwrap_or_default()
    };
    let detail = turn_error
        .filter(|message| !message.is_empty())
        .or_else(|| last_error.filter(|message| !message.is_empty()))
        .or_else(|| (!tail.is_empty()).then_some(tail))
        .unwrap_or_else(|| status.to_string());
    Err(failed(detail))
}

fn read_events(
    stdout: impl Read,
    progress: async_channel::Sender<Progress>,
) -> std::io::Result<(Option<String>, Option<String>)> {
    let (mut turn_error, mut last_error) = (None, None);
    let mut stdout = BufReader::new(stdout);
    let mut line = Vec::new();
    while stdout.read_until(b'\n', &mut line)? != 0 {
        let update = match std::str::from_utf8(&line)
            .ok()
            .and_then(pet_hatch::parse_event)
        {
            Some(Event::Started | Event::Working) => Some(Progress::Working),
            Some(Event::Status(text)) => Some(Progress::Status(text)),
            Some(Event::Failed(message)) => {
                turn_error = Some(message);
                None
            }
            Some(Event::Error(message)) => {
                last_error = Some(message);
                None
            }
            Some(Event::Finished) | None => None,
        };
        if let Some(update) = update {
            let _ = progress.try_send(update);
        }
        line.clear();
    }
    Ok((turn_error, last_error))
}

fn read_stderr(mut stderr: impl Read) -> String {
    const LIMIT: usize = 4_096;
    let mut tail = Vec::new();
    let mut chunk = [0; LIMIT];
    while let Ok(n @ 1..) = stderr.read(&mut chunk) {
        let discard = (tail.len() + n).saturating_sub(LIMIT);
        tail.drain(..discard);
        tail.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8_lossy(&tail).trim().to_owned()
}

fn import_generated(run_dir: &Path, dest: &Path) -> Result<PetPackage, Failure> {
    let invalid = |detail: String| Failure::new("Could not import the generated pet", detail);
    let source = run_dir.join("package");
    // Do not follow a model-created package or manifest symlink outside the run folder.
    let package = std::fs::symlink_metadata(&source).map_err(|e| invalid(e.to_string()))?;
    if !package.is_dir()
        || !std::fs::symlink_metadata(source.join("pet.json"))
            .map_err(|e| invalid(e.to_string()))?
            .is_file()
    {
        return Err(Failure::new(
            "The pet package must contain regular files inside the run folder",
            "",
        ));
    }
    let preview = load_package(&source, PetSource::Imported).map_err(|e| invalid(e.to_string()))?;
    if preview.manifest.version != SpriteVersion::V2
        || preview.manifest.spritesheet_path != Path::new("spritesheet.webp")
    {
        return Err(Failure::new(
            "The generated pet must be a v2 package with spritesheet.webp",
            "",
        ));
    }
    import_package(&source, dest).map_err(|e| invalid(e.to_string()))
}

#[cfg(test)]
mod import_tests {
    use super::import_generated;
    use std::{fs, path::PathBuf};

    #[test]
    fn pets_hatch_imports_only_a_valid_v2_package() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch =
            Scratch(std::env::temp_dir().join(format!("osdy-pets-hatch-{}", std::process::id())));
        let run = scratch.0.join("run");
        let source = run.join("package");
        let store = scratch.0.join("pets");
        fs::create_dir_all(&run).unwrap();
        assert_eq!(
            import_generated(&run, &store).unwrap_err().label,
            "Could not import the generated pet"
        );
        assert!(!store.exists());

        fs::create_dir(&source).unwrap();
        let write_manifest = |version| {
            fs::write(
                source.join("pet.json"),
                serde_json::json!({
                    "id": "luna", "displayName": "Luna", "description": "A cat",
                    "spriteVersionNumber": version, "spritesheetPath": "spritesheet.webp"
                })
                .to_string(),
            )
            .unwrap();
        };
        write_manifest(1);
        image::RgbaImage::new(1536, 1872)
            .save(source.join("spritesheet.webp"))
            .unwrap();
        assert_eq!(
            import_generated(&run, &store).unwrap_err().label,
            "The generated pet must be a v2 package with spritesheet.webp"
        );
        assert!(!store.exists());

        write_manifest(2);
        assert!(
            import_generated(&run, &store)
                .unwrap_err()
                .detail
                .contains("expected 1536x2288")
        );
        assert!(!store.exists());
        image::RgbaImage::new(1536, 2288)
            .save(source.join("spritesheet.webp"))
            .unwrap();
        let pet = import_generated(&run, &store).unwrap();
        assert_eq!(pet.manifest.display_name, "Luna");
        assert_eq!(pet.dir, store.join("luna"));
        for name in ["pet.json", "spritesheet.webp"] {
            assert_eq!(
                fs::read(pet.dir.join(name)).unwrap(),
                fs::read(source.join(name)).unwrap()
            );
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Process, Progress, run};
    use std::process::Command;
    use std::sync::Mutex;

    #[test]
    fn pets_hatch_fake_process_reports_progress_and_success() {
        let (tx, rx) = async_channel::bounded(8);
        let mut fake = Command::new("sh");
        fake.args(["-c", r#"printf '%s\n' '{"type":"turn.started"}' '{"type":"item.completed","item":{"type":"agent_message","text":"Hatching Luna."}}' '{"type":"turn.completed"}'"#]);
        assert!(run(&mut fake, &Mutex::new(Process::default()), tx).unwrap());
        assert!(matches!(rx.try_recv(), Ok(Progress::Working)));
        assert!(matches!(rx.try_recv(), Ok(Progress::Status(text)) if text == "Hatching Luna."));
    }

    #[test]
    fn pets_hatch_fake_process_uses_codex_error_then_stderr() {
        for (script, message) in [
            (
                r#"printf '%s\n' '{"type":"turn.failed","error":{"message":"Plan limit reached"}}'; exit 0"#,
                "Plan limit reached",
            ),
            ("echo 'not signed in' >&2; exit 17", "not signed in"),
        ] {
            let (tx, _rx) = async_channel::bounded(8);
            let mut fake = Command::new("sh");
            fake.args(["-c", script]);
            let failure = run(&mut fake, &Mutex::new(Process::default()), tx).unwrap_err();
            assert_eq!(failure.label, "Codex could not create the pet");
            assert_eq!(failure.detail, message);
        }
    }

    #[test]
    fn pets_hatch_fake_process_can_be_killed_after_it_starts() {
        let (tx, rx) = async_channel::bounded(8);
        let control = Mutex::new(Process::default());
        std::thread::scope(|scope| {
            let task = scope.spawn(|| {
                let mut fake = Command::new("sh");
                fake.args(["-c", r#"echo '{"type":"turn.started"}'; exec sleep 10"#]);
                run(&mut fake, &control, tx)
            });
            assert!(matches!(rx.recv_blocking(), Ok(Progress::Working)));
            control.lock().unwrap().cancel().unwrap();
            assert!(!task.join().unwrap().unwrap());
            assert!(control.lock().unwrap().child.is_none());
        });
    }
}
