//! A real terminal pane: the user's login shell in a PTY (alacritty_terminal's
//! `tty` + `EventLoop` + `Term`), painted cell-accurately with GPUI.

mod colors;
mod keys;
mod previews;
mod snapshot;
mod tee;

pub(crate) use previews::PreviewUrls;
pub(crate) use tee::TerminalFeed;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::CursorShape;
use gentle_core::double_interrupt::{self, DoubleInterrupt, Outcome};
use gentle_core::remote::protocol::{Terminal, TerminalAttached, TerminalSize};
use gentle_core::remote::terminals::SizeOwner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::platform::shell_idle::ShellIdle;
use crate::shared::banner::{self, BannerConfig, intro::Intro};
use crate::shared::pane::{PaneItem, PaneKind};
use crate::shared::ui;
use tee::{Output, TeePty};

/// Font size and padding in px at 100 %; they follow the interface size.
const FONT_SIZE: f32 = 13.;
const LINE_HEIGHT: f32 = 1.3;
const PADDING: f32 = 10.;

/// Seconds into the raccoon's opening when it starts to fade, and when the
/// terminal is clear again.
const OPENING_FADES: f32 = 4.2;
const OPENING_ENDS: f32 = 4.7;
/// Room in px the opening needs above its layout box, for its window's bar.
const OPENING_TOP: f32 = 56.;

/// The raccoon's antics over a terminal that was just opened. They play once
/// and leave early as soon as the terminal is used.
struct Opening {
    config: BannerConfig,
    /// When it was first drawn: a terminal opened out of sight waits.
    started: Option<Instant>,
}

/// The opening's opacity `elapsed` seconds in; `None` once it is over.
fn opening_opacity(elapsed: f32) -> Option<f32> {
    let left = (OPENING_ENDS - elapsed) / (OPENING_ENDS - OPENING_FADES);
    (left > 0.).then_some(left.min(1.))
}

/// The terminal's font size: its own chosen size at the interface zoom,
/// independent of the interface font size (which sets the rem).
fn font_size(window: &Window) -> Pixels {
    ui::terminal_px(FONT_SIZE, window.rem_size())
}

/// Events a terminal pane reports to its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The OSC title changed (or was reset); re-read [`TerminalView::title`].
    TitleChanged,
    /// The shell process exited; the workspace closes the pane.
    Exited,
    /// Ctrl+C twice at an idle prompt: close the pane like ⌘W would.
    CloseRequested,
}

/// Forwards PTY/terminal events from the I/O thread to the view.
#[derive(Clone)]
struct Listener(async_channel::Sender<TermEvent>);

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let _ = self.0.try_send(event);
    }
}

#[derive(Clone, Copy)]
struct TermDims {
    columns: usize,
    lines: usize,
}

impl From<TerminalSize> for TermDims {
    fn from(size: TerminalSize) -> Self {
        Self {
            columns: usize::from(size.cols),
            lines: usize::from(size.rows),
        }
    }
}

impl Dimensions for TermDims {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

/// Where the grid was last painted; shared with the paint closure so mouse
/// events can map pixels to cells.
struct Geometry {
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    owner: SizeOwner,
    layout: Option<Size<Pixels>>,
}

impl Geometry {
    fn window_size(&self) -> WindowSize {
        let size = self.owner.current();
        WindowSize {
            num_lines: size.rows,
            num_cols: size.cols,
            cell_width: f32::from(self.cell.width) as u16,
            cell_height: f32::from(self.cell.height) as u16,
        }
    }

    fn resize(
        &self,
        previous: TerminalSize,
        term: &mut Term<Listener>,
        pty: Option<&EventLoopSender>,
        output: &FairMutex<Output>,
    ) {
        let size = self.owner.current();
        if previous != size {
            term.resize(TermDims::from(size));
            if let Some(pty) = pty {
                let _ = pty.send(Msg::Resize(self.window_size()));
            }
            output.lock().size(size);
        }
    }

    /// Viewport cell under `position`, clamped to the grid, and the cell half.
    fn cell_at(&self, position: Point<Pixels>) -> (usize, usize, Side) {
        let cw = f32::from(self.cell.width).max(1.);
        let ch = f32::from(self.cell.height).max(1.);
        let x = f32::from(position.x - self.origin.x).max(0.);
        let y = f32::from(position.y - self.origin.y).max(0.);
        let dims = TermDims::from(self.owner.current());
        let col = ((x / cw) as usize).min(dims.columns.saturating_sub(1));
        let row = ((y / ch) as usize).min(dims.lines.saturating_sub(1));
        let side = if x - col as f32 * cw > cw / 2. {
            Side::Right
        } else {
            Side::Left
        };
        (row, col, side)
    }
}

/// Lets inventory tests feed exact PTY chunks without running a login shell.
#[cfg(test)]
pub(crate) struct TestPty;

#[cfg(test)]
impl Global for TestPty {}

pub struct TerminalView {
    term: Arc<FairMutex<Term<Listener>>>,
    output: Arc<FairMutex<Output>>,
    remote_id: String,
    child_code: Option<i32>,
    pty: Option<EventLoopSender>,
    error: Option<String>,
    focus_handle: FocusHandle,
    cwd: PathBuf,
    osc_title: Option<String>,
    exited: bool,
    /// The grid showed the alternate screen at the last wakeup.
    alternate: bool,
    geometry: Rc<RefCell<Geometry>>,
    /// The cell measured for a font size and family; measured again when the
    /// interface size or the terminal font changes.
    cell: Option<(Pixels, SharedString, Size<Pixels>)>,
    selecting: bool,
    scroll_accum: f32,
    /// Dead-key / IME composition in progress.
    marked: Option<String>,
    /// Tells whether the shell is idle at its prompt; `None` when it can't
    /// be told (a backend's shell, a PTY that didn't start), and then a
    /// double Ctrl+C never closes the pane.
    shell_idle: Option<ShellIdle>,
    /// A first Ctrl+C at an idle prompt, waiting for the second.
    double_interrupt: DoubleInterrupt,
    /// Counts the close hints shown, so each one runs its own fade.
    close_hints: u64,
    opening: Option<Opening>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        if !self.exited {
            self.output.lock().exit(None);
        }
        if let Some(pty) = &self.pty {
            let _ = pty.send(Msg::Shutdown);
        }
    }
}

/// The local login shell: its program and arguments.
#[cfg(unix)]
fn login_shell() -> (String, Vec<String>) {
    let program = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty() && Path::new(s).exists())
        .or_else(|| {
            Path::new("/bin/zsh")
                .exists()
                .then(|| "/bin/zsh".to_string())
        })
        .unwrap_or_else(|| "/bin/sh".to_string());
    (program, vec!["-l".to_string()])
}

/// The local login shell: its program and arguments.
#[cfg(windows)]
fn login_shell() -> (String, Vec<String>) {
    let program = std::env::var("COMSPEC")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "powershell.exe".to_string());
    (program, Vec::new())
}

/// Starts the PTY and its I/O thread. Also a way to ask whether the shell is
/// idle, for the local login shell only: a backend's shell (`wsl.exe`,
/// `ssh`) runs its jobs where this machine can't see them.
fn spawn_pty(
    cwd: &Path,
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    size: WindowSize,
    output: Arc<FairMutex<Output>>,
) -> anyhow::Result<(EventLoopSender, Option<ShellIdle>)> {
    // Where the project's agents run, the backend's login shell in the
    // project folder; there the folder is the backend's, so the PTY starts
    // from the user's home here.
    let (shell, working_directory, local) = match crate::features::backend::terminal(cwd) {
        Some(argv) => (
            tty::Shell::new(argv[0].clone(), argv[1..].to_vec()),
            dirs::home_dir().unwrap_or_else(std::env::temp_dir),
            None,
        ),
        None => {
            let (program, args) = login_shell();
            let working_directory = if cwd.is_dir() {
                cwd.to_path_buf()
            } else {
                dirs::home_dir().unwrap_or_else(|| cwd.to_path_buf())
            };
            (
                tty::Shell::new(program.clone(), args),
                working_directory,
                Some(program),
            )
        }
    };
    let env = HashMap::from([
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("COLORTERM".to_string(), "truecolor".to_string()),
        ("TERM_PROGRAM".to_string(), "GentleShell".to_string()),
    ]);
    // Windows has extra fields (`escape_args`): the update fills them.
    #[allow(clippy::needless_update)]
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut options = tty::Options {
        shell: Some(shell),
        working_directory: Some(working_directory),
        drain_on_exit: true,
        env,
        ..Default::default()
    };
    // A backend's argv carries paths with spaces: quote each argument.
    #[cfg(windows)]
    {
        options.escape_args = true;
    }
    let pty = tty::new(&options, size, 0)?;
    let shell_idle = local.and_then(|program| ShellIdle::new(&pty, &program));
    let event_loop = EventLoop::new(term, listener, TeePty(pty, output), true, false)?;
    let sender = event_loop.channel();
    event_loop.spawn();
    Ok((sender, shell_idle))
}

fn mono_font() -> Font {
    font(ui::terminal_mono())
}

impl TerminalView {
    /// Desktop and phone open the same pane, with different initial sizes.
    pub(crate) fn pane(
        cwd: PathBuf,
        initial_size: Option<TerminalSize>,
        window: &mut Window,
        cx: &mut App,
    ) -> PaneItem {
        let view = cx.new(|cx| Self::new(cwd, initial_size, window, cx));
        let focus = view.focus_handle(cx);
        let title_view = view.clone();
        PaneItem {
            kind: PaneKind::Terminal,
            view: view.into(),
            focus,
            title: Rc::new(move |cx: &App| title_view.read(cx).title()),
            unsaved: None,
        }
    }

    fn new(
        cwd: PathBuf,
        initial_size: Option<TerminalSize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        keys::install(cx);
        let (tx, rx) = async_channel::unbounded::<TermEvent>();
        let listener = Listener(tx);
        let owner = SizeOwner::new(initial_size);
        let dims = TermDims::from(owner.current());
        let output = Arc::new(FairMutex::new(Output::default()));
        let term = Arc::new(FairMutex::new(Term::new(
            TermConfig::default(),
            &dims,
            listener.clone(),
        )));
        let font_size = font_size(window);
        let cell = Self::measure_cell(font_size, window);
        let geometry = Geometry {
            origin: Point::default(),
            cell,
            owner,
            layout: None,
        };
        let spawn = || {
            spawn_pty(
                &cwd,
                term.clone(),
                listener,
                geometry.window_size(),
                output.clone(),
            )
            .map(|(sender, shell_idle)| (Some(sender), shell_idle))
        };
        #[cfg(test)]
        let spawn = || {
            if cx.has_global::<TestPty>() {
                Ok((None, None))
            } else {
                spawn()
            }
        };
        let (pty, shell_idle, error) = match spawn() {
            Ok((sender, shell_idle)) => (sender, shell_idle, None),
            Err(err) => (None, None, Some(err.to_string())),
        };

        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                let mut batch = vec![event];
                while let Ok(event) = rx.try_recv() {
                    batch.push(event);
                }
                let alive = this.update(cx, |this, cx| {
                    for event in batch {
                        this.on_term_event(event, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            term,
            output,
            remote_id: format!("term{}", cx.entity_id().as_u64()),
            child_code: None,
            pty,
            error,
            focus_handle: cx.focus_handle(),
            cwd,
            osc_title: None,
            exited: false,
            alternate: false,
            geometry: Rc::new(RefCell::new(geometry)),
            cell: Some((font_size, ui::terminal_mono(), cell)),
            selecting: false,
            scroll_accum: 0.,
            marked: None,
            shell_idle,
            double_interrupt: DoubleInterrupt::default(),
            close_hints: 0,
            opening: Some(Opening {
                config: banner::read_config(&pi_rpc::resolve_homes().config),
                started: None,
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn receive_pty_for_test(&self, bytes: &[u8]) {
        self.output.lock().bytes(bytes);
    }

    pub(crate) fn preview_urls(&self) -> Vec<(u64, String)> {
        self.output
            .lock()
            .previews
            .iter()
            .map(|(order, url)| (order, url.to_owned()))
            .collect()
    }

    pub(crate) fn remote_id(&self) -> Option<&str> {
        (!self.exited && self.error.is_none()).then_some(self.remote_id.as_str())
    }

    pub(crate) fn remote_terminal(&self) -> Option<Terminal> {
        Some(Terminal {
            id: self.remote_id()?.to_owned(),
            title: self.title().to_string(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            size: self.geometry.borrow().owner.current(),
        })
    }

    pub(crate) fn remote_attach(
        &mut self,
        size: TerminalSize,
        request_id: &str,
        cx: &mut Context<Self>,
    ) -> (TerminalAttached, TerminalFeed) {
        self.remote_resize(size, cx);
        // A fair lock alone releases its lease once it owns the grid. Hold
        // both so the I/O thread can't read upcoming bytes before the offset.
        let _lease = self.term.lease();
        let term = self.term.lock_unfair();
        let alternate = term.mode().contains(TermMode::ALT_SCREEN);
        let (offset, feed) = self.output.lock().attach(alternate);
        if self.exited {
            // Attached after the shell ended (a phone waiting for a quiet
            // moment): it still learns the end.
            feed.lock().exit(self.child_code);
        }
        let snapshot = snapshot::fit(&term, request_id, offset);
        (TerminalAttached { offset, snapshot }, feed)
    }

    /// How long the shell has been silent; see `Output::quiet_for`.
    pub(crate) fn output_quiet_for(&self) -> std::time::Duration {
        self.output.lock().quiet_for()
    }

    pub(crate) fn remote_resize(&mut self, size: TerminalSize, cx: &mut Context<Self>) {
        self.resize(|owner| owner.phone(size));
        cx.notify();
    }

    pub(crate) fn remote_input(
        &mut self,
        size: TerminalSize,
        data: String,
        cx: &mut Context<Self>,
    ) {
        self.resize(|owner| owner.phone(size));
        self.send_input(data.into_bytes(), cx);
    }

    fn resize(&self, update: impl FnOnce(&mut SizeOwner)) {
        let mut geometry = self.geometry.borrow_mut();
        let previous = geometry.owner.current();
        update(&mut geometry.owner);
        if previous != geometry.owner.current() {
            let _lease = self.term.lease();
            geometry.resize(
                previous,
                &mut self.term.lock_unfair(),
                self.pty.as_ref(),
                &self.output,
            );
        }
    }

    /// Whether a command runs at the shell's prompt, which closing the
    /// terminal (or quitting) stops. A shell this machine can't follow (a
    /// backend's) counts as idle: nothing tells.
    pub fn running_command(&self) -> bool {
        !self.exited && self.shell_idle.as_ref().is_some_and(|shell| !shell.idle())
    }

    /// OSC title if the shell set one, otherwise `user@cwd-leaf`.
    pub fn title(&self) -> SharedString {
        if let Some(title) = self.osc_title.as_ref().filter(|t| !t.trim().is_empty()) {
            return title.clone().into();
        }
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_default();
        let leaf = self
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.cwd.display().to_string());
        if user.is_empty() {
            leaf.into()
        } else {
            format!("{user}@{leaf}").into()
        }
    }

    fn measure_cell(font_size: Pixels, window: &mut Window) -> Size<Pixels> {
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&mono_font());
        let width = text_system
            .advance(font_id, font_size, 'm')
            .map(|s| s.width)
            .unwrap_or(font_size * 0.6);
        size(width, px((f32::from(font_size) * LINE_HEIGHT).round()))
    }

    fn cell_size(&mut self, window: &mut Window) -> Size<Pixels> {
        let font_size = font_size(window);
        let family = ui::terminal_mono();
        match &self.cell {
            Some((measured, measured_family, cell))
                if *measured == font_size && *measured_family == family =>
            {
                *cell
            }
            _ => {
                let cell = Self::measure_cell(font_size, window);
                self.cell = Some((font_size, family, cell));
                cell
            }
        }
    }

    fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return;
        }
        if let Some(pty) = &self.pty {
            let _ = pty.send(Msg::Input(bytes));
        }
    }

    /// Type `text` at the shell's prompt without pressing Enter, once the
    /// login shell has drawn it (the cursor left the origin, then settled), so
    /// the line editor receives it as typed input rather than early typeahead.
    /// Gives up waiting after a few seconds and types anyway.
    pub fn type_when_ready(&self, text: String, cx: &mut Context<Self>) {
        let term = self.term.clone();
        cx.spawn(async move |this, cx| {
            let started = std::time::Instant::now();
            let mut last = None;
            let mut steady = 0;
            while started.elapsed() < std::time::Duration::from_secs(6) {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let point = term.lock().grid().cursor.point;
                let moved = point.line.0 > 0 || point.column.0 > 0;
                steady = if moved && last == Some(point) {
                    steady + 1
                } else {
                    0
                };
                last = Some(point);
                if steady >= 3 {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| this.input(text.into_bytes(), cx));
        })
        .detach();
    }

    /// User input: jump back to the live screen, drop the selection, send.
    fn input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.resize(SizeOwner::desktop_input);
        self.send_input(bytes, cx);
    }

    fn send_input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.opening = None;
        if self.exited {
            return;
        }
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
        cx.notify();
    }

    fn on_term_event(&mut self, event: TermEvent, cx: &mut Context<Self>) {
        match event {
            TermEvent::Title(title) => {
                self.osc_title = Some(title);
                cx.emit(TerminalEvent::TitleChanged);
            }
            TermEvent::ResetTitle => {
                self.osc_title = None;
                cx.emit(TerminalEvent::TitleChanged);
            }
            TermEvent::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            }
            TermEvent::ClipboardLoad(_, format) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.write(format(&text).into_bytes());
            }
            TermEvent::ColorRequest(index, format) => {
                let rgb = colors::for_index(index, self.term.lock().colors());
                self.write(format(rgb).into_bytes());
            }
            TermEvent::PtyWrite(text) => self.write(text.into_bytes()),
            TermEvent::TextAreaSizeRequest(format) => {
                let size = self.geometry.borrow().window_size();
                self.write(format(size).into_bytes());
            }
            TermEvent::ChildExit(status) => self.child_code = status.code(),
            TermEvent::Exit => {
                if !self.exited {
                    // EventLoop drains remaining output between ChildExit and Exit.
                    self.output.lock().exit(self.child_code);
                    self.exited = true;
                    cx.emit(TerminalEvent::Exited);
                }
            }
            TermEvent::Wakeup => {
                let alternate = self.term.lock().mode().contains(TermMode::ALT_SCREEN);
                if std::mem::replace(&mut self.alternate, alternate) && !alternate {
                    self.output.lock().left_alternate();
                }
            }
            TermEvent::Bell | TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => {}
        }
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        if let Some(text) = self
            .term
            .lock()
            .selection_to_string()
            .filter(|t| !t.is_empty())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = if bracketed {
            // Strip ESC so pasted text cannot end the bracket early.
            let body = text.replace('\x1b', "");
            format!("\x1b[200~{body}\x1b[201~").into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        };
        self.input(bytes, cx);
    }

    /// Plain Tab is the shell's completion. The window's Root binds Tab to
    /// focus traversal, but the terminal's own binding outranks it (a deeper
    /// key context), so the key arrives here with the focus still in the pane.
    fn complete(&mut self, _: &keys::Complete, _: &mut Window, cx: &mut Context<Self>) {
        self.shell_key(keys::TAB, cx);
    }

    /// Shift+Tab is the shell's back-tab, the same way: menus and completion
    /// paging inside the shell, not reverse focus traversal.
    fn back_tab(&mut self, _: &keys::BackTab, _: &mut Window, cx: &mut Context<Self>) {
        self.shell_key(keys::BACK_TAB, cx);
    }

    /// A key the shell owns, sent once. A composition in progress keeps it,
    /// as it keeps every other key in `on_key_down`.
    fn shell_key(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if self.marked.is_some() {
            cx.propagate();
            return;
        }
        self.input(bytes.to_vec(), cx);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        let copy = if cfg!(target_os = "macos") {
            m.platform && !m.control && !m.alt && key == "c"
        } else {
            m.control && m.shift && key == "c"
        };
        let paste = if cfg!(target_os = "macos") {
            m.platform && !m.control && !m.alt && key == "v"
        } else {
            (m.control && m.shift && key == "v")
                || (cfg!(windows) && m.control && !m.alt && key == "v")
        };
        // Any other key drops a first Ctrl+C waiting for its second.
        let interrupt = !copy && self.marked.is_none() && keys::is_interrupt(ks);
        if !interrupt && self.double_interrupt.reset() {
            cx.notify();
        }
        if copy {
            self.copy_selection(cx);
            cx.stop_propagation();
            return;
        }
        if paste {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.paste(&text, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Composition in progress or plain text: the input handler delivers it.
        if self.marked.is_some() || keys::is_text_input(ks) {
            return;
        }
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = keys::key_to_bytes(ks, app_cursor) {
            // The interrupt always reaches the shell, the closing press too.
            let outcome = if interrupt {
                self.press_interrupt(event.is_held, cx)
            } else {
                Outcome::Interrupt
            };
            self.input(bytes, cx);
            cx.stop_propagation();
            if outcome == Outcome::Close {
                cx.emit(TerminalEvent::CloseRequested);
            }
        }
    }

    /// A Ctrl+C: at an idle prompt the first one shows the close hint for
    /// [`double_interrupt::WINDOW`] and a second within it closes the pane.
    /// The shell is asked before the interrupt goes out, so a press that
    /// stops a running command never arms the close.
    fn press_interrupt(&mut self, held: bool, cx: &mut Context<Self>) -> Outcome {
        let idle = !held && !self.exited && self.shell_idle.as_ref().is_some_and(ShellIdle::idle);
        let now = Instant::now();
        let outcome = self.double_interrupt.press(now, idle, held);
        if outcome == Outcome::Hint {
            self.close_hints += 1;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(double_interrupt::WINDOW)
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.double_interrupt.armed() == Some(now) {
                        this.double_interrupt.reset();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
        outcome
    }

    fn grid_point(&self, position: Point<Pixels>) -> (GridPoint, Side) {
        let (row, col, side) = self.geometry.borrow().cell_at(position);
        let offset = self.term.lock().grid().display_offset() as i32;
        (GridPoint::new(Line(row as i32 - offset), Column(col)), side)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.opening = None;
        window.focus(&self.focus_handle, cx);
        let (point, side) = self.grid_point(event.position);
        let mut term = self.term.lock();
        match term.selection.as_mut() {
            Some(selection) if event.modifiers.shift => selection.update(point, side),
            _ => {
                let ty = match event.click_count {
                    2 => SelectionType::Semantic,
                    n if n >= 3 => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                term.selection = Some(Selection::new(ty, point, side));
            }
        }
        drop(term);
        self.selecting = true;
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (point, side) = self.grid_point(event.position);
        if let Some(selection) = self.term.lock().selection.as_mut() {
            selection.update(point, side);
        }
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting = false;
        let mut term = self.term.lock();
        if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
            term.selection = None;
        }
        drop(term);
        cx.notify();
    }

    fn on_scroll_event(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line_height = f32::from(self.cell_size(window).height).max(1.);
        self.scroll_accum += f32::from(event.delta.pixel_delta(px(line_height)).y);
        let lines = (self.scroll_accum / line_height).trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_accum -= lines as f32 * line_height;
        if self.opening.take().is_some() {
            cx.notify();
        }
        let mode = *self.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) {
            let (row, col, _) = self.geometry.borrow().cell_at(event.position);
            let button = if lines > 0 { 64 } else { 65 };
            let report = format!("\x1b[<{button};{};{}M", col + 1, row + 1);
            self.write(report.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let app_cursor = mode.contains(TermMode::APP_CURSOR);
            let arrow = match (lines > 0, app_cursor) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            self.write(arrow.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }

    /// The opening's current frame, centered over the grid. It never takes
    /// the mouse or the keyboard, and stays away with reduced motion, from a
    /// shell that didn't start and from a pane too small for it.
    fn render_opening(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let opening = self.opening.as_mut()?;
        if cx.reduce_motion() || self.error.is_some() || self.exited {
            self.opening = None;
            return None;
        }
        let next_frame = canvas(
            |_, window, _| ui::request_animation_frame(window),
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        let veil = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(next_frame);
        // Nothing is measured before the first layout.
        let Some(pane) = self.geometry.borrow().layout else {
            return Some(veil);
        };
        let width = f32::from(pane.width);
        let (w, h) = Intro::Terminal.size(opening.config, width);
        if w == 0. || w > width || h + OPENING_TOP > f32::from(pane.height) {
            self.opening = None;
            return None;
        }
        let elapsed = opening
            .started
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let Some(opacity) = opening_opacity(elapsed) else {
            self.opening = None;
            return None;
        };
        Some(
            veil.flex()
                .items_center()
                .justify_center()
                .pt(px(OPENING_TOP))
                .opacity(opacity)
                .debug_selector(|| "terminal-opening".into())
                .child(Intro::Terminal.render(opening.config, width, elapsed)),
        )
    }

    /// Pixel bounds of the cursor cell, for IME candidate windows.
    fn cursor_bounds(&self) -> Bounds<Pixels> {
        let geometry = self.geometry.borrow();
        let term = self.term.lock();
        let point = term.grid().cursor.point;
        let row = point.line.0 + term.grid().display_offset() as i32;
        let origin = geometry.origin
            + gpui_kit::point(
                geometry.cell.width * point.column.0 as f32,
                geometry.cell.height * row.max(0) as f32,
            );
        Bounds::new(origin, geometry.cell)
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.marked.as_ref().map_or(0, |m| m.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| 0..m.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        self.input(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!new_text.is_empty()).then(|| new_text.to_string());
        self.opening = None;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.cursor_bounds())
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

// ── Painting ───────────────────────────────────────────────────────────────

/// A horizontal run of text painted from one origin.
struct Batch {
    row: usize,
    col: usize,
    text: String,
    runs: Vec<TextRun>,
    /// Undecorated spaces seen after the last glyph; only materialized when
    /// another glyph follows on the same row.
    pending_spaces: usize,
    next_col: usize,
    ascii: bool,
}

struct CursorPaint {
    bounds: Bounds<Pixels>,
    shape: CursorShape,
    focused: bool,
}

struct Frame {
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    batches: Vec<Batch>,
    cursor: Option<CursorPaint>,
    origin: Point<Pixels>,
    cell: Size<Pixels>,
}

#[derive(Clone, PartialEq)]
struct RunStyle {
    color: Hsla,
    bold: bool,
    italic: bool,
    underline: bool,
    undercurl: bool,
    strike: bool,
}

impl RunStyle {
    fn run(&self, len: usize) -> TextRun {
        let mut font = mono_font();
        if self.bold {
            font.weight = FontWeight::BOLD;
        }
        if self.italic {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: self.color,
            background_color: None,
            underline: (self.underline || self.undercurl).then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(self.color),
                wavy: self.undercurl,
            }),
            strikethrough: self.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(self.color),
            }),
        }
    }

    fn matches(&self, run: &TextRun) -> bool {
        run.color == self.color
            && (run.font.weight == FontWeight::BOLD) == self.bold
            && (run.font.style == FontStyle::Italic) == self.italic
            && run.underline.is_some() == (self.underline || self.undercurl)
            && run.underline.is_some_and(|u| u.wavy) == self.undercurl
            && run.strikethrough.is_some() == self.strike
    }
}

impl Batch {
    fn new(row: usize, col: usize, ascii: bool) -> Self {
        Self {
            row,
            col,
            text: String::new(),
            runs: Vec::new(),
            pending_spaces: 0,
            next_col: col,
            ascii,
        }
    }

    fn push(&mut self, text: &str, style: &RunStyle, width: usize) {
        if self.pending_spaces > 0 {
            // Blank cells between glyphs: never underlined or struck through.
            let plain = RunStyle {
                underline: false,
                undercurl: false,
                strike: false,
                ..style.clone()
            };
            self.push_run(&" ".repeat(self.pending_spaces), &plain);
            self.next_col += self.pending_spaces;
            self.pending_spaces = 0;
        }
        self.push_run(text, style);
        self.next_col += width;
    }

    fn push_run(&mut self, text: &str, style: &RunStyle) {
        self.text.push_str(text);
        match self.runs.last_mut() {
            Some(last) if style.matches(last) => last.len += text.len(),
            _ => self.runs.push(style.run(text.len())),
        }
    }
}

fn build_frame(
    term: &Term<Listener>,
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    focused: bool,
) -> Frame {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let overrides = content.colors;
    let selection = content.selection;
    let cursor = content.cursor;
    let cursor_visible = cursor.shape != CursorShape::Hidden;
    let solid_cursor = focused && cursor_visible && cursor.shape == CursorShape::Block;
    let selection_bg = {
        let mut c = ui::petal();
        c.a = 0.32;
        c
    };
    let cursor_text = colors::hsla(colors::background_default());

    let mut frame = Frame {
        backgrounds: Vec::new(),
        batches: Vec::new(),
        cursor: None,
        origin,
        cell,
    };
    let mut bg_run: Option<(usize, usize, usize, Hsla)> = None; // row, start col, end col, color
    let mut batch: Option<Batch> = None;
    let cell_origin = |row: usize, col: usize| {
        origin + gpui_kit::point(cell.width * col as f32, cell.height * row as f32)
    };

    let flush_bg = |frame: &mut Frame, run: Option<(usize, usize, usize, Hsla)>| {
        if let Some((row, start, end, color)) = run {
            let bounds = Bounds::new(
                cell_origin(row, start),
                size(cell.width * (end - start) as f32, cell.height),
            );
            frame.backgrounds.push((bounds, color));
        }
    };

    for indexed in content.display_iter {
        let point = indexed.point;
        let cell_ref = indexed.cell;
        let flags = cell_ref.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = (point.line.0 + offset).max(0) as usize;
        let col = point.column.0;
        let width = if flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };

        let mut fg = colors::hsla(colors::foreground(
            cell_ref.fg,
            overrides,
            flags.contains(Flags::DIM),
        ));
        let mut bg = colors::background(cell_ref.bg, overrides).map(colors::hsla);
        if flags.contains(Flags::INVERSE) {
            let new_bg = fg;
            fg = bg.unwrap_or(cursor_text);
            bg = Some(new_bg);
        }
        if selection.is_some_and(|s| s.contains(point)) {
            bg = Some(selection_bg);
        }
        let is_cursor = cursor_visible && point == cursor.point;
        if is_cursor {
            let row_px = cell_origin(row, col);
            frame.cursor = Some(CursorPaint {
                bounds: Bounds::new(row_px, size(cell.width * width as f32, cell.height)),
                shape: cursor.shape,
                focused,
            });
            if solid_cursor {
                fg = cursor_text;
            }
        }
        if flags.contains(Flags::HIDDEN) {
            fg.a = 0.;
        }

        // Backgrounds, merged per row.
        match (&mut bg_run, bg) {
            (Some((r, _, end, color)), Some(c)) if *r == row && *end == col && *color == c => {
                *end = col + width
            }
            (_, Some(c)) => {
                flush_bg(&mut frame, bg_run.take());
                bg_run = Some((row, col, col + width, c));
            }
            (_, None) => flush_bg(&mut frame, bg_run.take()),
        }

        // Text.
        let decorated = flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        let c = cell_ref.c;
        let blank = (c == ' ' || c == '\0' || c == '\t') && !decorated;
        let contiguous = batch
            .as_ref()
            .is_some_and(|b| b.row == row && b.next_col + b.pending_spaces == col);
        if blank {
            if let Some(b) = batch.as_mut().filter(|_| contiguous) {
                b.pending_spaces += width;
            }
            continue;
        }
        let mut text = String::new();
        text.push(if c == '\0' { ' ' } else { c });
        if let Some(zerowidth) = cell_ref.zerowidth() {
            text.extend(zerowidth.iter());
        }
        let ascii = text.is_ascii() && width == 1;
        let style = RunStyle {
            color: fg,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(
                Flags::UNDERLINE
                    | Flags::DOUBLE_UNDERLINE
                    | Flags::DOTTED_UNDERLINE
                    | Flags::DASHED_UNDERLINE,
            ),
            undercurl: flags.contains(Flags::UNDERCURL),
            strike: flags.contains(Flags::STRIKEOUT),
        };
        // Non-ASCII glyphs (wide chars, box drawing, fallback fonts) get their
        // own origin so they never push the rest of the row off the grid.
        let joins = contiguous && ascii && batch.as_ref().is_some_and(|b| b.ascii);
        if !joins {
            if let Some(done) = batch.take() {
                frame.batches.push(done);
            }
            batch = Some(Batch::new(row, col, ascii));
        }
        if let Some(b) = batch.as_mut() {
            b.push(&text, &style, width);
        }
    }
    flush_bg(&mut frame, bg_run.take());
    if let Some(done) = batch.take() {
        frame.batches.push(done);
    }
    frame
}

fn paint_frame(frame: Frame, font_size: Pixels, window: &mut Window, cx: &mut App) {
    for (bounds, color) in &frame.backgrounds {
        window.paint_quad(fill(*bounds, *color));
    }
    let cursor_color = ui::petal_active();
    if let Some(cursor) = frame
        .cursor
        .as_ref()
        .filter(|c| c.focused && c.shape == CursorShape::Block)
    {
        window.paint_quad(quad(
            cursor.bounds,
            px(2.),
            cursor_color,
            px(0.),
            transparent_black(),
            BorderStyle::default(),
        ));
    }
    let text_system = window.text_system().clone();
    for batch in &frame.batches {
        let origin = frame.origin
            + gpui_kit::point(
                frame.cell.width * batch.col as f32,
                frame.cell.height * batch.row as f32,
            );
        let line = text_system.shape_line(batch.text.clone().into(), font_size, &batch.runs, None);
        let _ = line.paint(origin, frame.cell.height, TextAlign::Left, None, window, cx);
    }
    if let Some(cursor) = frame.cursor {
        let b = cursor.bounds;
        match (cursor.focused, cursor.shape) {
            (true, CursorShape::Block) | (_, CursorShape::Hidden) => {}
            (true, CursorShape::Beam) => {
                window.paint_quad(fill(
                    Bounds::new(b.origin, size(px(2.), b.size.height)),
                    cursor_color,
                ));
            }
            (true, CursorShape::Underline) => {
                let origin = b.origin + gpui_kit::point(px(0.), b.size.height - px(2.));
                window.paint_quad(fill(
                    Bounds::new(origin, size(b.size.width, px(2.))),
                    cursor_color,
                ));
            }
            _ => {
                window.paint_quad(outline(b, cursor_color, BorderStyle::default()));
            }
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("TerminalView");
        let cell = self.cell_size(window);
        let font_size = font_size(window);
        let focused = self.focus_handle.is_focused(window);
        self.term.lock().is_focused = focused;
        let term = self.term.clone();
        let pty = self.pty.clone();
        let output = self.output.clone();
        let geometry = self.geometry.clone();
        let focus_handle = self.focus_handle.clone();
        let entity = cx.entity();
        let opening = self.render_opening(cx);

        let grid = canvas(
            move |bounds, _window, _cx| {
                let cols = ((bounds.size.width / cell.width).floor() as u16).max(2);
                let rows = ((bounds.size.height / cell.height).floor() as u16).max(1);
                let mut geometry = geometry.borrow_mut();
                let previous = geometry.owner.current();
                let changed = geometry.layout.replace(bounds.size) != Some(bounds.size)
                    || geometry.cell != cell;
                geometry.origin = bounds.origin;
                geometry.cell = cell;
                geometry.owner.layout(TerminalSize { cols, rows }, changed);
                let _lease = term.lease();
                let mut term = term.lock_unfair();
                geometry.resize(previous, &mut term, pty.as_ref(), &output);
                build_frame(&term, bounds.origin, cell, focused)
            },
            move |bounds, frame, window, cx| {
                window.handle_input(&focus_handle, ElementInputHandler::new(bounds, entity), cx);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint_frame(frame, font_size, window, cx)
                });
            },
        )
        .size_full();

        div()
            .id("terminal")
            .key_context(keys::CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .p(rems(PADDING / 16.))
            .font_family(ui::terminal_mono())
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::complete))
            .on_action(cx.listener(Self::back_tab))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll_event))
            .child(grid)
            .children(opening)
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    div()
                        .absolute()
                        .top(rems(PADDING / 16.))
                        .left(rems(PADDING / 16.))
                        .right(rems(PADDING / 16.))
                        .child(
                            ui::well_box()
                                .text_size(rems(12. / 16.))
                                .text_color(ui::danger())
                                .child(
                                    crate::shared::i18n::t("Could not start the shell: {error}")
                                        .replace("{error}", &error),
                                ),
                        ),
                )
            })
            .when(self.exited, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom(rems(PADDING / 16.))
                        .right(rems(PADDING / 16.))
                        .child(ui::chip(
                            crate::shared::i18n::t("Process exited"),
                            ui::faint(),
                        )),
                )
            })
            .when(self.double_interrupt.armed().is_some(), |this| {
                // In the interface's font: the terminal's draws ⌃ as ^.
                this.child(
                    div()
                        .absolute()
                        .bottom(rems(PADDING / 16.))
                        .right(rems(PADDING / 16.))
                        .child(ui::close_hint(
                            self.close_hints,
                            cx.theme().font_family.clone(),
                        )),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BannerConfig, Geometry, Listener, OPENING_ENDS, OPENING_FADES, Opening, SizeOwner,
        TermDims, TerminalView, TestPty, build_frame, opening_opacity,
    };
    use alacritty_terminal::index::Side;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
    use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, gpui, point, px, size};
    use std::time::{Duration, Instant};

    /// A terminal without a shell in a 1000 × 700 window, its opening `ago`
    /// seconds in.
    fn opened(
        ago: f32,
        still: bool,
        cx: &mut TestAppContext,
    ) -> (Entity<TerminalView>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(still);
            cx.set_global(TestPty);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            TerminalView::new(std::env::temp_dir(), None, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(700.)));
        view.update(cx, |view, cx| {
            // Whatever the user's `banner.json` says.
            view.opening = Some(Opening {
                config: BannerConfig::default(),
                started: Instant::now().checked_sub(Duration::from_secs_f32(ago)),
            });
            cx.notify();
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn playing(cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        cx.debug_bounds("terminal-opening").is_some()
    }

    #[test]
    fn the_opening_fades_out_and_ends() {
        assert_eq!(opening_opacity(0.), Some(1.));
        assert_eq!(opening_opacity(OPENING_FADES), Some(1.));
        let half = opening_opacity((OPENING_FADES + OPENING_ENDS) / 2.).unwrap();
        assert!((half - 0.5).abs() < 0.01);
        assert_eq!(opening_opacity(OPENING_ENDS), None);
    }

    #[gpui::test]
    fn a_new_terminal_plays_the_opening_until_it_is_used(cx: &mut TestAppContext) {
        let (view, cx) = opened(0., false, cx);
        assert!(playing(cx));
        assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) > 0);
        view.update(cx, |view, cx| view.input(b"l".to_vec(), cx));
        assert!(!playing(cx), "typing clears it");

        let (_, cx) = opened(0., false, cx);
        assert!(playing(cx));
        cx.simulate_click(point(px(500.), px(300.)), Modifiers::default());
        assert!(!playing(cx), "a click clears it");
    }

    #[gpui::test]
    fn the_opening_leaves_by_itself_and_asks_for_no_more_frames(cx: &mut TestAppContext) {
        let (view, cx) = opened(OPENING_ENDS, false, cx);
        assert!(!playing(cx));
        assert!(view.read_with(cx, |view, _| view.opening.is_none()));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    }

    #[gpui::test]
    fn reduced_motion_or_a_small_pane_skips_the_opening(cx: &mut TestAppContext) {
        let (_, cx) = opened(0., true, cx);
        assert!(!playing(cx));
        let (_, cx) = opened(0., false, cx);
        assert!(playing(cx));
        cx.simulate_resize(size(px(1000.), px(150.)));
        cx.update(|window, _| window.refresh());
        assert!(!playing(cx));
    }

    fn term_with(bytes: &[u8]) -> Term<Listener> {
        let (tx, _rx) = async_channel::unbounded();
        let mut term = Term::new(
            Config::default(),
            &TermDims {
                columns: 20,
                lines: 4,
            },
            Listener(tx),
        );
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, bytes);
        term
    }

    #[test]
    fn frame_batches_keep_glyphs_on_the_grid() {
        let term = term_with("\x1b[4mab\x1b[0m  cd 日x\r\n\x1b[41m  \x1b[0m".as_bytes());
        let frame = build_frame(&term, point(px(0.), px(0.)), size(px(8.), px(16.)), true);
        let batches: Vec<_> = frame
            .batches
            .iter()
            .map(|b| (b.row, b.col, b.text.as_str()))
            .collect();
        assert_eq!(batches, vec![(0, 0, "ab  cd"), (0, 7, "日"), (0, 9, "x")]);
        // Underline stops at the glyphs; the gap is a plain run.
        let first = &frame.batches[0].runs;
        assert_eq!(first.iter().map(|r| r.len).collect::<Vec<_>>(), vec![2, 4]);
        assert!(first[0].underline.is_some() && first[1].underline.is_none());
        // One merged red background quad on row 1, two cells wide.
        assert_eq!(frame.backgrounds.len(), 1);
        let (bounds, _) = frame.backgrounds[0];
        assert_eq!((bounds.origin.y, bounds.size.width), (px(16.), px(16.)));
        // Cursor sits after the background on row 1.
        let cursor = frame.cursor.expect("cursor");
        assert_eq!(cursor.bounds.origin, point(px(16.), px(16.)));
    }

    #[test]
    fn mouse_positions_map_to_clamped_cells() {
        let geometry = Geometry {
            origin: point(px(10.), px(10.)),
            cell: size(px(8.), px(17.)),
            owner: SizeOwner::new(None),
            layout: None,
        };
        assert!(matches!(
            geometry.cell_at(point(px(10.), px(10.))),
            (0, 0, Side::Left)
        ));
        assert!(matches!(
            geometry.cell_at(point(px(10. + 8. * 3. + 6.), px(10. + 17. * 2.))),
            (2, 3, Side::Right)
        ));
        assert!(matches!(
            geometry.cell_at(point(px(5000.), px(5000.))),
            (23, 79, Side::Right)
        ));
        assert!(matches!(
            geometry.cell_at(point(px(0.), px(0.))),
            (0, 0, Side::Left)
        ));
    }
}
