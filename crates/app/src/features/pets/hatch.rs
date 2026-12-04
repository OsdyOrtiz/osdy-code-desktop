//! Owns the one Codex generation job and hands its validated package to Pets.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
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
        run_dir: Option<PathBuf>,
    },
    Cancelled,
}

pub enum Progress {
    PreparingTools,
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
    fn spawn(&mut self, command: &mut Command) -> std::io::Result<Option<&mut Child>> {
        if self.cancelled {
            return Ok(None);
        }
        self.child = Some(command.spawn()?);
        Ok(self.child.as_mut())
    }

    // Reap the direct child without waiting for EOF on inherited pipes.
    fn wait(control: &Mutex<Self>) -> std::io::Result<Option<ExitStatus>> {
        loop {
            {
                let mut process = control.lock().unwrap();
                let status = process.child.as_mut().unwrap().try_wait();
                if !matches!(status, Ok(None)) {
                    process.child = None;
                    return if process.cancelled { Ok(None) } else { status };
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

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
    run_dir: Option<PathBuf>,
}

impl Failure {
    fn new(label: &'static str, detail: impl ToString) -> Self {
        Self {
            label,
            detail: detail.to_string(),
            run_dir: None,
        }
    }

    fn in_folder(mut self, folder: PathBuf) -> Self {
        self.run_dir = Some(folder);
        self
    }

    fn state(self) -> State {
        let label = t(self.label);
        let mut message = if self.detail.is_empty() {
            label.to_owned()
        } else {
            format!("{label}: {}", self.detail)
        };
        if self.label == RUNTIME_FAILURE {
            message.push('\n');
            message.push_str(t(
                "Check that uv or Python 3 can install Pillow, then try again.",
            ));
        }
        State::Failed {
            message,
            run_dir: self.run_dir,
        }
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
            status: Progress::PreparingTools,
            started,
        },
        control: Some(control.clone()),
    };
    let (tx, rx) = async_channel::bounded(32);
    let (done, result) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new()
        .name("pet-hatch".into())
        .spawn(move || {
            let result = generate(
                request,
                &data_dir,
                &control,
                tx.clone(),
                pi_rpc::find_program,
            );
            let _ = done.try_send(result);
            tx.close();
        })
    {
        *cx.global_mut::<Hatch>() = Hatch {
            state: Failure::new("Could not start companion creation", error).state(),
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
        let result = result.recv().await.unwrap_or_else(|error| {
            Err(Failure::new("Could not finish companion creation", error))
        });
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
        let generated = match (cancelled, result) {
            (true, _) | (_, Ok(None)) => {
                cx.update(|cx| cx.global_mut::<Hatch>().state = State::Cancelled);
                return;
            }
            (_, Err(error)) => {
                cx.update(|cx| cx.global_mut::<Hatch>().state = error.state());
                return;
            }
            (_, Ok(Some(generated))) => generated,
        };
        cx.update(|cx| {
            cx.global_mut::<Hatch>().state = State::Running {
                status: Progress::Importing,
                started,
            }
        });
        let result = cx
            .background_executor()
            .spawn(async move { pets::with_store(|| generated.import(&dest)) })
            .await;
        cx.update(|cx| {
            let state = match result {
                Ok(package) => {
                    let name = package.manifest.display_name.clone();
                    pets::select_imported(package, cx);
                    State::Done { name }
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
                *status = Progress::Status(format!(
                    "{}: {error}",
                    t("Could not cancel companion creation")
                ));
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
    resolve: impl Fn(&str) -> Option<PathBuf>,
) -> Result<Option<Generated>, Failure> {
    let binary = resolve("codex").ok_or_else(|| Failure::new("Codex CLI not found", ""))?;
    let run_dir = create_run_dir(&request, data_dir)
        .map_err(|error| Failure::new("Could not create the companion run folder", error))?;
    let result = (|| {
        let Some(python) = prepare_runtime(data_dir, control, resolve)? else {
            return Ok(None);
        };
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
        let _ = progress.try_send(Progress::Starting);
        let argv = request.argv(&binary, &run_dir, &python);
        let mut command = Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(&run_dir)
            .env("PATH", pi_rpc::child_path())
            .env("PYTHON", python)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("TMPDIR", &run_dir)
            .env("TMP", &run_dir)
            .env("TEMP", &run_dir);
        run(&mut command, control, progress, &run_dir)
    })();
    match result {
        Ok(output) => Ok(output.map(|output| Generated {
            run_dir,
            last_agent_message: output.last_agent_message,
        })),
        Err(error) => Err(error.in_folder(run_dir)),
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

const PIPE_GRACE: Duration = Duration::from_secs(3);
const STDERR_TAIL: usize = 4_096;
const RUNTIME_FAILURE: &str = "Could not prepare the companion's Python tools";

fn prepare_runtime(
    data_dir: &Path,
    control: &Mutex<Process>,
    resolve: impl Fn(&str) -> Option<PathBuf>,
) -> Result<Option<PathBuf>, Failure> {
    let cache = dunce::canonicalize(data_dir)
        .map_err(|error| Failure::new(RUNTIME_FAILURE, error))?
        .join("pet-runtime");
    let venv = cache.join("venv");
    let python = venv.join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    });

    let probe = |python: &Path| {
        let mut command = Command::new(python);
        command.args(["-I", "-B", "-c", "from PIL import Image"]);
        tool(&mut command, "Pillow", control)
    };
    if python.is_file() {
        match probe(&python) {
            Ok(true) => return Ok(Some(python)),
            Ok(false) => return Ok(None),
            Err(_) => {} // Try installing Pillow again below.
        }
    }

    let (installer, uv) = if let Some(uv) = resolve("uv") {
        (uv, true)
    } else if let Some(python) = resolve("python3") {
        (python, false)
    } else {
        return Err(Failure::new(
            "Install uv or Python 3 with venv support, then try again.",
            "",
        ));
    };
    std::fs::create_dir_all(&cache).map_err(|error| Failure::new(RUNTIME_FAILURE, error))?;

    if !python.is_file() {
        let mut create = Command::new(&installer);
        create.current_dir(&cache);
        let name = if uv {
            create.arg("venv").arg(&venv);
            "uv venv"
        } else {
            create.args(["-m", "venv"]).arg(&venv);
            "python3 -m venv"
        };
        if !tool(&mut create, name, control)? {
            return Ok(None);
        }
    }
    let (mut install, name) = if uv {
        let mut cmd = Command::new(installer);
        cmd.args(["pip", "install", "--python"])
            .arg(&python)
            .arg("pillow");
        (cmd, "uv pip install")
    } else {
        let mut cmd = Command::new(&python);
        cmd.args(["-m", "pip", "install", "pillow"]);
        (cmd, "python -m pip install")
    };
    install.current_dir(&cache);
    if !tool(&mut install, name, control)? || !probe(&python)? {
        return Ok(None);
    }
    Ok(Some(python))
}

fn tool(command: &mut Command, name: &str, control: &Mutex<Process>) -> Result<bool, Failure> {
    let failed =
        |detail: &dyn std::fmt::Display| Failure::new(RUNTIME_FAILURE, format!("{name}: {detail}"));
    let stderr = {
        let mut process = control.lock().unwrap();
        let Some(child) = process
            .spawn(
                command
                    .env("PATH", pi_rpc::child_path())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped()),
            )
            .map_err(|error| failed(&error))?
        else {
            return Ok(false);
        };
        child.stderr.take().unwrap()
    };
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(read_stderr(stderr));
    });
    let Some(status) = Process::wait(control).map_err(|error| failed(&error))? else {
        return Ok(false);
    };
    let tail = recv
        .recv_timeout(PIPE_GRACE)
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    if !status.success() {
        return Err(if tail.is_empty() {
            failed(&status)
        } else {
            failed(&tail)
        });
    }
    Ok(true)
}

/// Save stdout before parsing it, and send stderr straight to its log so
/// descendants holding stderr open cannot delay the result.
fn run(
    command: &mut Command,
    control: &Mutex<Process>,
    progress: async_channel::Sender<Progress>,
    run_dir: &Path,
) -> Result<Option<pet_hatch::RunOutput>, Failure> {
    let log_error = |error| Failure::new("Could not save the Codex run logs", error);
    let events_log = File::create_new(run_dir.join("codex-events.jsonl")).map_err(log_error)?;
    let stderr_path = run_dir.join("codex-stderr.txt");
    let stderr_log = File::create_new(&stderr_path).map_err(log_error)?;
    let stderr_reader = File::open(&stderr_path).map_err(log_error)?;
    let stdout = {
        let mut process = control.lock().unwrap();
        let Some(child) = process
            .spawn(
                command
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(stderr_log),
            )
            .map_err(|error| Failure::new("Could not start the Codex CLI", error))?
        else {
            return Ok(None);
        };
        child.stdout.take().unwrap()
    };
    let (out, events) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = out.send(read_events(stdout, events_log, progress));
    });
    let failed = |detail: String| Failure::new("Codex could not create the companion", detail);
    let Some(status) = Process::wait(control).map_err(|error| failed(error.to_string()))? else {
        return Ok(None);
    };
    let output = events
        .recv_timeout(PIPE_GRACE)
        .map_err(|error| Failure::new("Could not finish reading Codex output", error))?
        .map_err(log_error)?;
    let stderr = stderr_file_tail(stderr_reader).map_err(log_error)?;
    if let Some(detail) = output.failure_detail(status.success(), &stderr, &status.to_string()) {
        return Err(failed(detail));
    }
    Ok(Some(output))
}

fn read_events(
    stdout: impl Read,
    mut log: impl Write,
    progress: async_channel::Sender<Progress>,
) -> std::io::Result<pet_hatch::RunOutput> {
    let mut output = pet_hatch::RunOutput::default();
    let mut stdout = BufReader::new(stdout);
    let mut line = Vec::new();
    while stdout.read_until(b'\n', &mut line)? != 0 {
        log.write_all(&line)?;
        let update = match std::str::from_utf8(&line)
            .ok()
            .and_then(pet_hatch::parse_event)
            .and_then(|event| output.record(event))
        {
            Some(Event::Started | Event::Working) => Some(Progress::Working),
            Some(Event::Status(text)) => Some(Progress::Status(text)),
            _ => None,
        };
        if let Some(update) = update {
            let _ = progress.try_send(update);
        }
        line.clear();
    }
    Ok(output)
}

fn stderr_file_tail(mut file: File) -> std::io::Result<String> {
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(STDERR_TAIL as u64)))?;
    let mut tail = Vec::new();
    file.take(STDERR_TAIL as u64).read_to_end(&mut tail)?;
    Ok(String::from_utf8_lossy(&tail).trim().to_owned())
}

fn read_stderr(mut stderr: impl Read) -> std::io::Result<String> {
    let mut tail = Vec::new();
    let mut chunk = [0; STDERR_TAIL];
    loop {
        let n = stderr.read(&mut chunk)?;
        if n == 0 {
            return Ok(String::from_utf8_lossy(&tail).trim().to_owned());
        }
        let discard = (tail.len() + n).saturating_sub(STDERR_TAIL);
        tail.drain(..discard);
        tail.extend_from_slice(&chunk[..n]);
    }
}

/// A successful Codex exit is not evidence that it actually made a package.
#[derive(Debug)]
struct Generated {
    run_dir: PathBuf,
    last_agent_message: Option<String>,
}

impl Generated {
    fn import(self, dest: &Path) -> Result<PetPackage, Failure> {
        let source = self.run_dir.join("package");
        let result = if valid_generated_package(&source) {
            import_package(&source, dest)
                .map_err(|error| Failure::new("Could not import the generated companion", error))
        } else {
            Err(Failure::new(
                "Codex finished without creating the companion",
                self.last_agent_message.unwrap_or_default(),
            ))
        };
        result.map_err(|error| error.in_folder(self.run_dir))
    }
}

fn valid_generated_package(source: &Path) -> bool {
    // Do not follow a model-created package or manifest symlink outside the run folder.
    if !std::fs::symlink_metadata(source).is_ok_and(|meta| meta.is_dir())
        || !std::fs::symlink_metadata(source.join("pet.json")).is_ok_and(|meta| meta.is_file())
    {
        return false;
    }
    load_package(source, PetSource::Imported).is_ok_and(|preview| {
        preview.manifest.version == SpriteVersion::V2
            && preview.manifest.spritesheet_path == Path::new("spritesheet.webp")
    })
}

#[cfg(test)]
mod import_tests {
    use super::Generated;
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
        let import = || {
            Generated {
                run_dir: run.clone(),
                last_agent_message: None,
            }
            .import(&store)
        };
        let missing = import().unwrap_err();
        assert_eq!(
            missing.label,
            "Codex finished without creating the companion"
        );
        assert_eq!(missing.detail, "");
        assert_eq!(missing.run_dir.as_deref(), Some(run.as_path()));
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
        assert_eq!(import().unwrap_err().label, missing.label);
        assert!(!store.exists());

        write_manifest(2);
        assert_eq!(import().unwrap_err().label, missing.label);
        assert!(!store.exists());
        image::RgbaImage::new(1536, 2288)
            .save(source.join("spritesheet.webp"))
            .unwrap();
        let pet = import().unwrap();
        assert_eq!(pet.manifest.display_name, "Luna");
        assert_eq!(pet.dir().unwrap(), store.join("luna"));
        for name in ["pet.json", "spritesheet.webp"] {
            assert_eq!(
                fs::read(pet.dir().unwrap().join(name)).unwrap(),
                fs::read(source.join(name)).unwrap()
            );
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Generated, Process, Progress, Request, generate, run};
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        process::Command,
        sync::Mutex,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "osdy-pets-hatch-fake-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dunce::canonicalize(dir).unwrap())
        }

        fn script(&self, name: &str, body: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        fn generate(
            &self,
            codex: &Path,
            installer: Option<(&str, &Path)>,
        ) -> Result<Option<Generated>, super::Failure> {
            let (tx, _rx) = async_channel::bounded(8);
            generate(
                Request::new("", "cat", None).unwrap(),
                &self.0,
                &Mutex::new(Process::default()),
                tx,
                |name| match name {
                    "codex" => Some(codex.to_owned()),
                    name => installer
                        .filter(|(kind, _)| name == *kind)
                        .map(|(_, path)| path.to_owned()),
                },
            )
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pets_hatch_runtime_failure_stops_before_codex_and_reports_stderr() {
        let scratch = Scratch::new();
        let codex = scratch.script("codex", "touch codex-started");
        let uv = scratch.script(
            "uv",
            r#"
            if [ "$1" = venv ]; then
                mkdir -p "$2/bin"
                printf '#!/bin/sh\nexit 18\n' > "$2/bin/python"
                chmod +x "$2/bin/python"
            else
                echo 'Pillow unavailable' >&2
                exit 17
            fi
        "#,
        );
        let missing = scratch.generate(&codex, None).unwrap_err();
        assert_eq!(
            missing.label,
            "Install uv or Python 3 with venv support, then try again."
        );
        assert_eq!(missing.detail, "");
        assert!(!missing.run_dir.unwrap().join("codex-started").exists());
        let failure = scratch.generate(&codex, Some(("uv", &uv))).unwrap_err();
        assert_eq!(
            failure.label,
            "Could not prepare the companion's Python tools"
        );
        assert_eq!(failure.detail, "uv pip install: Pillow unavailable");
        let folder = failure.run_dir.unwrap();
        assert!(!folder.join("codex-started").exists());
        assert!(!folder.join("codex-events.jsonl").exists());
        assert!(!scratch.0.join("pets").exists());
    }

    #[test]
    fn pets_hatch_empty_success_shows_last_agent_message_and_keeps_logs() {
        let scratch = Scratch::new();
        let uv = scratch.script(
            "uv",
            r#"
            if [ "$1" = venv ]; then
                mkdir -p "$2/bin"
                printf '#!/bin/sh\n[ -f "$0.pillow" ]\n' > "$2/bin/python"
                chmod +x "$2/bin/python"
            else
                [ "$1 $2 $3 $5" = 'pip install --python pillow' ]
                [ -x "$4" ]
                touch "$4.pillow"
            fi
        "#,
        );
        let events = concat!(
            "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"Starting.\"}}\n",
            "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"No package.\\nImage tool unavailable.\"}}\n",
            "{\"type\":\"item.updated\",\"item\":{\"type\":\"agent_message\",\"text\":\"Not final.\"}}\n",
            "{\"type\":\"turn.completed\"}\n",
        );
        let codex = scratch.script("codex", &format!(
            "[ \"$PYTHON\" = \"$(cd ../.. && pwd)/pet-runtime/venv/bin/python\" ]\n[ -f \"$PYTHON.pillow\" ]\n[ \"$PYTHONDONTWRITEBYTECODE\" = 1 ]\ncat <<'EOF'\n{events}EOF\necho 'CLI diagnostics' >&2"
        ));
        let store = scratch.0.join("pets");
        let generated = scratch
            .generate(&codex, Some(("uv", &uv)))
            .unwrap()
            .unwrap();
        let folder = generated.run_dir.clone();
        let failure = generated.import(&store).unwrap_err();
        assert_eq!(
            failure.label,
            "Codex finished without creating the companion"
        );
        assert_eq!(failure.detail, "No package.\nImage tool unavailable.");
        assert_eq!(failure.run_dir.as_ref(), Some(&folder));
        assert_eq!(
            fs::read_to_string(folder.join("codex-events.jsonl")).unwrap(),
            events
        );
        assert_eq!(
            fs::read_to_string(folder.join("codex-stderr.txt")).unwrap(),
            "CLI diagnostics\n"
        );
        assert!(!store.exists());
    }

    #[test]
    fn pets_hatch_python_fallback_imports_a_valid_package_and_reuses_the_runtime() {
        let scratch = Scratch::new();
        let python3 = scratch.script(
            "python3",
            r#"
            [ "$1 $2" = '-m venv' ]
            mkdir -p "$3/bin"
            cat > "$3/bin/python" <<'EOF'
#!/bin/sh
set -eu
case "$*" in
    '-m pip install pillow') touch "$0.pillow" ;;
    '-I -B -c from PIL import Image') [ -f "$0.pillow" ] ;;
    *) exit 19 ;;
esac
EOF
            chmod +x "$3/bin/python"
        "#,
        );
        let codex = scratch.script("codex", r#"
            "$PYTHON" -I -B -c 'from PIL import Image'
            mkdir package
            cp ../../fixture.webp package/spritesheet.webp
            printf '%s\n' '{"id":"luna","displayName":"Luna","spriteVersionNumber":2,"spritesheetPath":"spritesheet.webp"}' > package/pet.json
        "#);
        image::RgbaImage::new(1536, 2288)
            .save(scratch.0.join("fixture.webp"))
            .unwrap();
        let store = scratch.0.join("pets");
        for installer in [Some(("python3", python3.as_path())), None] {
            let pet = scratch
                .generate(&codex, installer)
                .unwrap()
                .unwrap()
                .import(&store)
                .unwrap();
            assert_eq!(pet.manifest.display_name, "Luna");
            assert_eq!(pet.dir().unwrap(), store.join("luna"));
        }
    }

    #[test]
    fn pets_hatch_fake_process_reports_progress_and_success() {
        let (tx, rx) = async_channel::bounded(8);
        let mut fake = Command::new("sh");
        fake.args(["-c", r#"printf '%s\n' '{"type":"turn.started"}' '{"type":"item.completed","item":{"type":"agent_message","text":"Hatching Luna."}}' '{"type":"turn.completed"}'"#]);
        let scratch = Scratch::new();
        assert!(
            run(&mut fake, &Mutex::new(Process::default()), tx, &scratch.0)
                .unwrap()
                .is_some()
        );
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
            let scratch = Scratch::new();
            let failure =
                run(&mut fake, &Mutex::new(Process::default()), tx, &scratch.0).unwrap_err();
            assert_eq!(failure.label, "Codex could not create the companion");
            assert_eq!(failure.detail, message);
        }
    }

    #[test]
    fn pets_hatch_fake_process_can_be_killed_after_it_starts() {
        let (tx, rx) = async_channel::bounded(8);
        let control = Mutex::new(Process::default());
        let scratch = Scratch::new();
        std::thread::scope(|scope| {
            let task = scope.spawn(|| {
                let mut fake = Command::new("sh");
                fake.args(["-c", r#"echo '{"type":"turn.started"}'; exec sleep 10"#]);
                run(&mut fake, &control, tx, &scratch.0)
            });
            assert!(matches!(rx.recv_blocking(), Ok(Progress::Working)));
            control.lock().unwrap().cancel().unwrap();
            assert!(task.join().unwrap().unwrap().is_none());
            assert!(control.lock().unwrap().child.is_none());
        });
    }
}
