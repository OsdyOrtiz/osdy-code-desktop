# Architecture

Osdy Code Desktop is a native desktop application written in Rust. Its architecture is a **modular monolith by feature**: it ships as a single application, but keeps explicit boundaries between the UI, pure logic and external integrations.

## Goals

- Preserve observable behavior during refactors.
- Give each feature a small public API and private internal details.
- Separate pure rules and transformations from GPUI, processes, files and operating system APIs.
- Avoid abstractions without a current need: no crate per screen, and no trait with a single implementation just to simulate decoupling.
- Allow deterministic tests of state, transitions, parsers and edge cases.

## Current components

```mermaid
flowchart TD
    Main["app: startup and composition"] --> Features["GPUI features"]
    Features --> State["Feature state"]
    Features --> Core["core: pure logic"]
    State --> Core
    Features --> Rpc["pi-rpc: process and JSONL protocol"]
    Features --> Platform["Platform: Git, terminal, files, browser and updates"]
    Features --> Shared["Shared UI, themes and assets"]
    Rpc --> Backend["Gentle Shell"]
    Platform --> OS["Operating system"]
```

| Component | Responsibility |
| --- | --- |
| `crates/app` | Binary, composition, feature state, GPUI views, and the effects (files, processes, sound) of the logic that lives in `core`. |
| `crates/core` (`gentle-core`) | Pure logic with no GPUI or IO: transcript and subagent activity models, tool summaries, permission mode, jobs and ODD phase, `/` command routing, `notifications.json` policy, usage and statistics models, and the profile and model routing model. |
| `crates/pi-rpc` | Backend resolution and launch, JSONL transport, authentication and protocol types. |
| `packaging` | Packaging and distribution integration per operating system. |

`crates/pi-rpc` is a stable boundary: it knows nothing about GPUI, windows, tabs or visual components. `crates/app` depends on it, never the other way around.

`crates/core` depends on nothing in the project (neither `app` nor `pi-rpc`) and not on GPUI; its dependencies are only for pure work (parsing, text, images, spreadsheets). It compiles the same on macOS, Windows and Linux: it contains no platform-specific code except the syntax of the policy's `file:` paths, chosen with `cfg!(windows)` at compile time. When a module mixed pure logic and effects, the pure part lives in `core`, and the effectful part stays in `app` and calls it:

| `core` | Stays in `app` |
| --- | --- |
| `transcript`, `activity`, `tools`, `commands` | `session/agents.rs`: `now_ms` (system clock). |
| `background`: what an agent runs in background (running subagents and jobs) and the one light an agent, tab or workspace shows | `session/agents.rs`: counting from the helpers and jobs; `workspace/`: adding it up per tab and workspace and drawing the lights. |
| `devices`: the device hub's list (plus AVDs it hasn't seen), launch-intent and device-command detection in agents' shell commands | `devices/`: the hub process and API, the panel (tabs, docked or floating, web viewer per device), `gentle-device`, the agents' instructions, SDK and simctl discovery. |
| `remote`: the phone contract (`protocol`: requests parsed, results, errors and events with the contract's field names), the conversation's wire form and when to patch or resend it (`wire`), the route the bridge listens on and the addresses the local network one accepts (`route`), the internet route's link, QR and records (`relay`), this computer's Tailscale address from `tailscale status --json` (`tailscale`), the paired-device store's format (`devices`) | `remote/`: the bridge's on/off, route and port in `settings.json`, looking every 30 s for this computer's address (the `tailscale` CLI, or `lan.rs` on the local network route), the internet route's connection to the relay (`relay.rs`: identity, admission, Noise, and the same session loop as the server), the WebSocket server (`server.rs`: an accept thread and one per phone, `hello` against `remote-devices.json`, and connection-owned terminal attachments), Configuration › Devices. `inventory.rs` reads and updates live workspace panes on GPUI. |
| `remote::terminals`: bounded output queues, frame pacing and who owns the terminal's size | `terminal/`: the real PTY (`tee.rs` counts raw bytes and queues them only for attached phones), the ANSI snapshot of the Alacritty grid (`snapshot.rs`), and the view that applies desktop or phone sizes. `workspace/` lists those panes and opens or closes them through the desktop's tab and pane paths. |
| `scroll`: row weights from content, the scroll estimate for rows not laid out yet, the steady thumb rule | `session/view/rail.rs` and `transcript_list.rs`: recording on-screen row heights, drawing the rail. |
| `music`: gentle-stream's `ctl --json` envelope (the player's state and its structured errors) and the cache folder `setup-samples` uses | `music/`: running `gentle-stream ctl` per request, polling, the ♪ popover; `setup/music.rs`: finding and installing the player. |
| `web`: http(s) URL extraction, loopback filtering and log punctuation, `same_page` (one browser card per page); `browser`: `gentle-browser` ops and arguments, targets, profiles and their store ids, how cards open (`CardLayout`: docked or floating, the docked column's width, a floating card's size; `browserCard` in the app's `settings.json`); `screen`: `gentle-screen` ops and arguments, key chords, which processes input may reach | `browser/` and session events: in-app browser card (floating, or docked in the window's right column with a draggable divider; `shared/floating.rs` holds the geometry, `Mode` and the dock's width rule shared with the device panel) and `WebSurface` (also hosted in a workspace tab by `browser/tab.rs`'s `BrowserView`), agents driving pages (`automation.rs`, `automation.js`, `cli.rs`, the `browser` tool); `workspace/stages.rs`: one card per page whoever opens it (the design canvas, `gentle-open`, a dev-server URL and `gentle-browser open` reuse the card already on that page; `gentle-browser open --external` starts the dedicated external Chrome window, `browser/chrome.rs`, in a browser tab through `BrowserView::launch_external`, the launch Generate manual uses, without its paired chat or editor); `screen/`: `gentle-screen` (`cli.rs`, the `screen` tool, the OS per platform); `platform/shims.rs` writes the `gentle-open`, `gentle-browser`, `gentle-device` and `gentle-screen` shims. |
| `gentle_state`: `PermissionMode`, jobs, phase inference | `shared/gentle_state.rs`: reading and saving `permission-mode.json` (the fallback for a Shell without Desktop RPC's permission slice). |
| `credits`: parsing `CREDITS.md` (groups by `##` heading, `- Name (@login)` people, GitHub login validation) | `settings/pages/about.rs`: embedding the file with `include_str!`, the About page. |
| `notifications`: `Alert`, policy validation and changes; `alert_timing`: `Gate` and `ContextLatch` | `alerts/`: file cache and writing, playback, bundled tones, notifying the window. |
| `double_interrupt`: when a second Ctrl+C closes a terminal or agent pane (`WINDOW`, idle at both presses, key repeats and other keys) | `terminal/`: the keystrokes and the hint's timer; `session/`: the same for an agent (idle: no turn or `!command` running), ahead of Copy; `shared/ui.rs`: the close hint; `platform/shell_idle.rs`: asking the OS whether the shell is idle at its prompt. |
| `text::first_line` | `shared/ui.rs`: the remaining presentation utilities. |
| `usage`: subscription window models and parsers (Codex, NaN), grouping, account claim; session records, statistics aggregation, ISO dates and civil days | `usage/`: reading `auth.json`, resolving keys (`$VAR`, `!command`), HTTP requests, walking and caching session files, clock and local time offset. |
| `profiles`: routing model, `profiles.json` format, pins, agent frontmatter, notes | `profiles/`: homes and agent discovery, atomic writes, saved and materialized routing, Pi settings, pin and worktree files, Make default. |
| `hydration`: the water reminder's settings (`hydration` in the app's `settings.json`) and when the next one is due | `hydration/`: the clock from launch, the timer, saving the setting, the drops animation. |
| `pets`: manifest parsing and validation, atlas size checks, listing and import, animation timing, state priority and settings JSON | `pets/`: decodes the chosen Osdy Pal companion and draws it in the window's bottom-right corner. It animates from every live agent (all tabs, workspaces and windows), in this priority: waiting for you, reviewing, running, subagents or background jobs running (the `jumping` row), failed (for 4 s after a turn ends in an error), idle. `pets/activity.rs` keeps each agent's signals; bubbles and sounds follow only the visible tab's agent. With reduce motion, it holds the first idle frame. |
| `active_break`: the active break reminder's settings (`activeBreak` in the same desktop file; off by default) and when the next one is due | `active_break/`: an independent launch clock, the same interval policy, and a stretch card whose preview doesn't reset the timer. |
| `diagnostics`: a recording's lines (header, sample per tab and process tree, each tab's backend startup steps and the login `PATH` read), grouping a process table into the trees under the app, rates, file names and retention, and the report that ranks a recording | `diagnostics/`: the sampler (`sysinfo`, the tabs, writing the file), each tab's `StartupClock`, `--diagnostics-report`; `shared/diagnostics.rs`: the frame, render and poll counters every view calls, and the launch the startup steps count from. |
| `markdown`: where the Mermaid blocks are in a document; a sent message as the Markdown its bubble renders (`sent_message`: HTML fragments literal, line breaks kept; `trim_folded`) | `files/mermaid.rs`: drawing them with merman's CLI (installed on demand by `setup`), measured with the system sans font, light or dark theme, and swapping them for images in the file preview and the conversation (`session/view.rs`: `shown_markdown`, `markdown_view`), with the install banner where they can't be drawn yet; `session/view.rs`: the bubble (`BubbleText`, `user_bubble`), its images only from `data:` URLs and local files (`files::offline_image`). |
| `preview`: the file pane's size limits: what loads at once, what waits for Load anyway, what never loads, what shows without syntax colors | `files/viewer.rs`: reading files and running git off the UI thread, the notice and its Load anyway button, the *Plain text* chip. |
| `docs`: the skill's `docs-check` report, each document's standing and front-matter title | `docs/`: the Architecture docs screen, installing the skill (`gentle-shell install`), running `docs-check` with Node, listing `docs/`. |
| `fuzzy`: fuzzy scoring and file ranking | `palette/`: walking files, reading branches with git. |
| `prompt_history`: the composer's sent prompts and where ↑/↓ are in them (draft kept, seeded from a resumed conversation) | `session/submit.rs`: recording at send, the ↑/↓ keystrokes (first and last line, `/` menu first) and putting a prompt in the composer. |
| `attachments`: a file's card data (name, size as `<n> B`/`KB`/`MB`) and the path a prompt names it by (relative to the agent's folder when inside it, else absolute) with the `Attached files:` block, and that block split back out of a sent message (the text and the paths, or the file names where the files have no cards: a preview, a session's title); why a file was refused (`Rejection` and its text); the long-paste limits, `[Pasted text #N]` tokens (find, remove, renumber, expand) and a paste's card preview; the `[Image #N]` chips of messages sent before images left the composer | `session/attachments.rs`: reading a dropped or picked path, sniffing an image's format by its bytes (20 MB cap, BMP and TIFF re-encoded as PNG), the RPC `images` payload and the decode cache conversation thumbnails are drawn from; `session/view.rs`: the tab's one drop target (`follow_file_drag`, `render_drop_veil`, `attach_paths`), which takes a path dropped from Finder (`ExternalPaths`) and one dragged out of the file tree (`files::FileDrag`); `files/mod.rs`: `FileDrag`, the payload a tree row carries. |
| `backend`: where agents, terminals, git and Setup run (this computer, a WSL distro, a command), its `settings.json` value, the WSL distro a folder implies, host ↔ backend paths both ways, the launch and terminal argv, the login PATH probe and `wsl.exe --list --verbose` | `backend/`: reading and saving the choice, probing the backend, staging the app's files there, `git` and `gentle-shell` commands through it, the backend's homes, listing WSL's distros; `setup/remote.rs`: Setup's checks there; `settings/runs_on.rs`: the Configuration section. |
| `ides`: code editors and IDEs (VS Code and its forks, Zed, Sublime Text, Xcode, Visual Studio, Android Studio, JetBrains, …), where each installs per OS, versioned-folder matching and the launch command | `platform/ides.rs`: probing those folders and the PATH, launching the editor; `files/tree.rs` and `history/view.rs`: the ⋯ menus' "Open in …". |
| `web_browsers`: where agents' pages open (`agentPages` in the app's `settings.json`: inside the app, or in the user's browser, the default when never chosen) and which browser (`externalBrowser`: the system's default or a catalogued one — Safari, Chrome, Chromium, Arc, Dia, Firefox, Zen, LibreWolf, Brave, Edge, Opera, Vivaldi, Orion, …), where each installs per OS, which choice applies, the http(s)-only URL check and the launch command (`open -a <App> <url>` on macOS, the browser's program with the URL elsewhere, never a shell) | `platform/browsers.rs`: probing those folders, the PATH and Flatpak exports (with `platform::ides`' lookup), starting the browser; `browser/external.rs`: the saved choices and opening a page outside the app (the card's ↗; falls back to the system's default when the chosen browser is gone); `workspace/stages.rs`: routing agents' pages (`gentle-open`, dev-server URLs, the design canvas; each picked-out URL opens outside once per window); `settings/browser.rs`: Configuration › Emulators › Browser. |
| `display_server`: which display server the window uses on Linux (`linux_window`: X11, through XWayland under a Wayland session, unless `GENTLE_SHELL_GPUI_WAYLAND` asks for Wayland or no X server is named) | `platform/display.rs`: reading the session's variables and starting GPUI on X11 (`with_windowing`); `browser/linux.rs`: GTK on X11; `session/lifecycle.rs`: the design canvas's launch variable. |
| `sessions`: session summary, folder name from cwd, ordering, ISO dates and relative time; `branch`: the messages a session file resumes to (its active branch, compactions and context edits, as Pi's `get_messages` lists them) | `sessions/`: finding and reading `.jsonl` files (line scanning is tied to reading), cache, reading the file a restored tab resumes (`resumed_messages`); `session/lifecycle.rs`: showing it while the backend starts. |
| `git`: status parsers (v1 and v2), numstat, the Changes tab's groups (staged, unstaged, untracked, in that order), refs, stash, worktrees (and where a new one goes), submodules, ahead/behind; `log` records, the commit graph's lanes and the Git pane's filter; `activity` the Git pane's year of commits as a grid of days (weeks, shades, month labels); `ops` pull modes, reset modes, the command git stopped in (merge, rebase, cherry-pick, revert) and how to continue or abort it, a commit's changed files, rewording a summary; diff trimming | `git/`: running `git`, counting lines of untracked files, stage, commit, push and branch operations, reading the commits a scope reaches (`log.rs`) and the last year's for the activity strip (`mod.rs`), the Git pane's actions (`ops.rs`); `history/`: the Git pane and painting the graph. |
| `version`: stable versions, comparison and Gentle Shell update offer | `updates/`: launcher cache, npm query, clock. |
| `engram`: observation model and query encoding | `memory/`: HTTP requests to Engram; `notes.rs`, the ones of the Database assistant. |
| `held_queue`: the desktop-held message queue (FIFO with stable ids, edit and remove, one head per settled turn, pause and resume, putting a refused send back at the front) | `session/submit.rs` holds a plain prompt sent mid-turn; `session/events.rs` sends the head when a turn settles; `session/rpc.rs` (`dispatch_held`) sends it as an idle `prompt` with its attachments; `session/view/held_queue.rs` draws the queue and its edit dialog. Pi's own queue (`queue_update`) stays a separate count. |
| `workspaces`: unique workspace names; tab multi-selection rules (toggle, range, pin decision, active index after multiple closes); workspace reordering and index remapping; what closing a workspace's last tab does (`LastTabClose`: saved value, unknown values ask); sidebar widths (limits, window share, clamp-only drag); workspace groups (new ids, membership against known groups, ungrouping on delete, navigator rows and which members a collapsed group still shows) | `workspaces/`: saved model (uses `PaneTree`), reading and writing `workspaces.json` (optional, desktop-only `groups` and per-workspace `group` fields in v1: malformed groups are skipped and unknown references load ungrouped, so group data never costs a workspace or tab); `workspace/tab_panel.rs`: tab placement, pinning, closing and multi-selection menus; `workspace/last_tab.rs`: the last-tab choice, the "Close the workspace too?" dialog and closing the workspace; `settings/workspaces.rs`: its Configuration section. |
| `quit`: what quitting would interrupt or lose (`Running`: agents at work or waiting, subagents, background jobs, terminals' running commands, unsaved files) and the question's text | `workspace/quit.rs`: counting it in every workspace and asking before ⌘Q / Ctrl+Q, the menu's Quit or the window's close button quits (`app/mod.rs` routes them there; Linux's drawn close button too, `workspace/render.rs`); `terminal/` tells whether a command runs at the prompt (`platform/shell_idle.rs`). |
| `genui`: the `gentle_ui` diagram spec (parsing, limits, normalization), its layered auto-layout and hit testing, the change list between two versions (diff, apply, human-readable sentences), the `/gentle-ui:event` command line and the Agent UI mode (`mode`: saved value, launch variable, mode command) | `genui/`: the Pi extension it ships (`gentle-ui.ts`, written by `extension.rs`), surfaces rebuilt from the transcript (`GenUi`), the diagram view (`DiagramView`: viewport, pointer and keyboard edits, undo, send) and its painting; `mode.rs`: the Agent UI choice every tab follows. |
| `canvas`: canvas tabs' whiteboard model after Tern's canvas blocks (shapes, Tern's 16-color palette, fill, pen types and sizes, which of them show on each kind of shape (`Kind::controls`, `Style::adopt`), the file format), perfect-freehand ink outlines (`freehand`), geometry, hit testing, lasso and box selection, the camera, copy and paste, the undo history, and what its agent reads, edits and sees of it (`agent`: the flat shape form, ops applied all or nothing, the SVG of an area); exporting it (`export`: the selection, or every shape, framed with a margin as an SVG with images embedded, and the file name) | `canvas/`: the view (`CanvasView`: tools, gestures, keys, saving the file), painting (shapes tessellated once in page units, only moved onto the screen each frame), the tool bar, zoom pill (with the Export button: PNG or SVG, saved where the user picks; `export.rs`, the outcome a `CanvasEvent::Notice` the workspace shows), style panel (only the controls the current tool and the selection show) and minimap, and the agent floating over it (`agent.rs`: a `SessionView` in a card, started with the `gentle-canvas.ts` extension it installs; answering its requests, rasterizing shots). The workspace handles that agent's events as an agent pane's (`on_session_event`) and saves its conversation with the canvas pane. |
| `office/`: `art` draws pixel sprites; `world` assigns rooms, people and desks and plans their routes. | `office/`: `OfficeView` reads open sessions through `feed`, paints the scene and routes panel actions to the owning session. Windows share `Assignments` and the character catalog, but keep separate cameras, selections and animation clocks. |
| `pets`: Codex package validation, companion settings and animation frame timing; `pet_archive`: guarded ZIP import and export | `settings/pages/osdy_pal.rs` hosts the `pets/` studio in **Configuration → Osdy Pal**: its live pose and bubble previews, library, inspector, file pickers and Codex generation UI. The real companion animates from every agent independently. |
| `sql`: SQL Server's side of the Database screen that needs no server: a script's `GO` batches (`batches`), the statements worth a question first (`guard`), commenting lines (`edit`), the T-SQL behind the forms (`scripts`; `scripts::shrink`, giving disk back), the object explorer's tree and queries (`catalog`) and a table's `CREATE` (`table_script`), saved connections without their passwords (`connection`), and results filtered, sorted and as CSV, tab-separated text (`results`) or an Excel workbook (`xlsx`). What a database holds (`schema`), for completing (`complete`), the functions a script can call (`functions`: the server's, in one list with their cards, that completing and coloring (`highlight`) also read, and how one is searched and written), diagrams (`diagram`) and the assistant (`agent`: what it is told and may ask for; `agent::memory`: what it may keep); layout (`format`); history, favorites and masked passwords (`library`); starting scripts (`templates`) and searching code (`search`). Execution plans, and what the assistant would get of one (`plan`). Scripts that write data or a table: a grid's edits (`rows`), a table's design, its warnings and checks (`design`), a file into a table (`import`); and scripts of objects and their data (`dump`). An anonymized copy, from what each column seems to hold to every batch of a run, in order (`anonymize`) | `database/`: a thread per connection with Microsoft's TDS driver (`driver.rs`), its values as text (`values.rs`), the opening over the saved list (`intro.rs`), that list, the databases detached from it and the passwords in the system's credential store (`store.rs`), and the screen (`screen.rs`): a view per server (`view.rs`) with its object explorer and its queries (`query.rs`), each with a connection, a script and results of its own, and the forms that write a script, show it and run it (`forms/`). See [Database](#database) for its parts and how it writes. The window owns the screen, outside every workspace, and keeps it alive while hidden; `workspace/database.rs` has the title bar's switch and `workspace/database_window.rs` its own window. See [ADR-0011](adr/0011-native-sql-server-client.md) and, for its assistant, [ADR-0012](adr/0012-isolated-database-assistant.md). |
| `commands`: `/gentle:changes` routes to the review screen (`Screen::Changes`) | `review/`: the review screen (`ReviewView`), a modal over the window (`Overlay::Review`, Esc closes it like the other screens): a `files::FileView` diff (Split · Unified) beside its own `files::ChangesView`, which polls while the review is open; the composer's `±` and `/gentle:changes` open it (`workspace/overlays.rs` `open_review`). |

## Layout

```text
crates/
├── app/
│   └── src/
│       ├── main.rs              # startup: CLI, single instance, saved login PATH file, toolchain PATH, config adoption
│       ├── app/                 # composition root (mod.rs): GPUI, themes, shortcuts, menus, window; integration.rs registers panels and sidebar
│       ├── cli.rs               # arguments (`[FOLDER] [--cwd] [-p TEXT]`) and initial folder
│       ├── features/            # one folder per feature; its entry point is mod.rs
│       │   ├── session/  workspace/  workspaces/  sessions/  palette/  profiles/  settings/  usage/  setup/
│       │   ├── browser/  devices/  music/  files/  terminal/  git/  history/  providers/  memory/  onboarding/  notices/  alerts/  hydration/  pets/  docs/
│       │   └── app_update/  updates/  welcome/  genui/  diagnostics/  canvas/  office/  review/  database/
│       ├── platform/            # OS integration: single instance, agent command shims, Dock and window icons, installed editors, power state, whether a terminal's shell is idle
│       └── shared/              # pieces used by several features, with no logic of their own:
│                                # ui, overlay (live indicators' layer), floating, themes, backdrop (theme scenes), assets, banner, surge, pane, gentle_state
├── core/                        # shared pure logic (gentle-core)
└── pi-rpc/
```

Paths follow the folder: `crate::features::session`, `crate::shared::ui`, `crate::platform::instance`. Each feature is a `features/<name>/` folder: `mod.rs` keeps its public types and API, and child modules add `impl` blocks and mark what they share as `pub(super)`. A new feature goes in `features/` as a folder even if it starts as a single file; something moves to `shared/` only when more than one feature uses it and it has no product logic.

`core` grows one complete behavior at a time and only with pure logic; anything that needs IO, processes, the clock or GPUI stays in `app` and calls `core`. No traits or adapters are introduced just to move something into `core`.

## Anatomy of a feature

A large feature can be split by responsibility:

```text
feature/
├── mod.rs          # public API and coordination
├── state.rs        # its own state and models
├── update.rs       # pure transitions, if any
├── effects.rs      # processes, network, files and async tasks
└── view/           # render and purely visual state
```

This shape is a guideline, not a mandatory template. A small feature should stay a single module.

### Current session boundary

`SessionView` is a tab: one `gentle-shell --mode rpc` backend and its conversation. Its logic is split by responsibility into `impl SessionView` blocks in sibling modules; `session/mod.rs` keeps the struct, the constructor, the public API used by the window (`workspace/mod.rs`), notifications to the window (`SessionEvent`, `sync_chrome`), actions and module wiring:

```text
session/
├── mod.rs          # SessionView, constructor, public API, actions and window utilities
├── state.rs        # groups of fields that change together and their pure transitions
├── events.rs       # RPC events, extension UI requests, stderr/output, Git refreshes and generative UI surface requests (send, ask, expand)
├── rpc.rs          # request/response, state read from the backend and commands (model, compact, export, sessions, prompts)
├── lifecycle.rs    # startup, restart (now or at end of turn), resume and conversation reset
├── submit.rs       # composer submission: `!` shell, built-ins, native screens and attachments
├── agents.rs       # agents panel
├── builtins.rs     # command classification and capture of extension output (pure)
├── attachments.rs  # image validation, payload and decode cache; reading a dropped or picked path (the pure rules live in `core`'s `attachments`)
└── view.rs, view/  # render (see below)
```

`state.rs` groups the backend and its lifecycle (`Backend`: process state, version, stderr, pending prompt and session, pending restart), models and thinking level (`Models`), usage and compaction (`Usage`), extension UI (`ExtensionUi`: dialogs, statuses, widgets, usage limits and recent toasts), turn activity (`TurnActivity`: phase, queue, jobs and helpers), the todo island (`TodoIsland`) and Git state (`GitStatus`). Event interpretations that don't need GPUI (phase and jobs of a tool call, queue count, Gentle Design canvas, level of a `notify`) are pure functions or methods with tests in `events.rs`; effects (requests, timers, notifications) stay in `SessionView` methods.

### Current session view boundary

`session/view.rs` keeps the composition (`Render`), the sync of what is derived from the conversation (`sync_view`, rendered Markdown), the rendering of conversation items (tool cards, thinking, messages, notices) and the pieces shared by several views. Each visual responsibility of the composer and the conversation lives in a child module that exposes to the view only the API it needs:

```text
session/
├── view.rs                   # Render, conversation rows and shared pieces
└── view/
    ├── live.rs               # timers and transient visual state
    ├── transcript_list.rs    # rows, measurements and caches of the virtualized list
    ├── cards.rs              # extension custom message cards
    ├── composer.rs           # composer: context ring, attachments, text and bottom bar
    ├── activity.rs           # activity line and status chips (jobs, widgets, usage, helpers, limits)
    ├── slash_menu.rs         # `/` command menu and its keyboard handling
    ├── model_picker.rs       # model picker, search and keyboard handling
    ├── profile_picker.rs     # session profile chip: bound profile, switch, clear, manage
    ├── effort.rs             # effort control (thinking level) and its slider
    ├── permissions.rs        # permission mode chip and picker
    ├── dialogs.rs            # extension dialogs and their keyboard handling
    └── todo_island.rs        # todo island over the conversation
```

`transcript_list.rs` owns the row shape, the computation of partial updates, the cache of prepared data and the GPUI list state. `view.rs` decides what content to render for each row, but does not directly modify the list's internal structure.

The agent tab is one drop target for both a drag from Finder and one from the file tree (`files::FileDrag`): `view.rs` follows the drag (`follow_file_drag`, since GPUI has no drag-leave hook) and veils the tab (`render_drop_veil`) while it lasts, and both payloads go through `submit.rs`'s `attach_paths`, so the rules for folders, duplicates and warnings stay in one place.

Child modules add their own `impl SessionView` blocks; what another module consumes is marked `pub(super)`, and what `session/mod.rs` uses is marked `pub(in crate::features::session)` or re-exported from `view.rs`. The width constants (`NARROW`, `TINY`), the collapse states and the shared pieces (`clock`, `image_tile`, `number_badge`) stay in `view.rs`.

### Other split features

Each one keeps its public type and API in the parent file; child modules add their own `impl` blocks and mark what they share as `pub(super)`.

```text
workspace/mod.rs     # Workspace, types (Pane, Tab, Space, Overlay) and public API
workspace/
├── layout.rs       # pane split calculations, tiling direction, drop zones
├── panes.rs        # create, split, focus and close panes
├── closed.rs       # reopening closed panes and tabs where they were
├── spaces.rs       # named workspaces
├── menu.rs         # right-click menus (workspace, tab, empty area) and inline workspace rename
├── tabs.rs         # tabs and renaming
├── persistence.rs  # snapshot and saving
├── actions.rs      # shortcut handlers
├── overlays.rs     # overlay screens, palette and max animation
├── stages.rs       # web and device cards, tiling, the title bar's instance tray
├── view.rs         # title bar, tabs and panes
└── render.rs       # impl Render

profiles/mod.rs      # ProfilesView, ProfilesEvent, state and queries
profiles/
├── env.rs          # homes, gentle-pi package and agent discovery
├── files.rs        # atomic writes, profiles.json, models.json, settings.json, loading
├── pins.rs         # repository pins (files and Git worktree)
├── apply.rs        # route materialization, orchestrator and Make default
├── draft.rs        # draft edits (model, effort, tier)
├── actions.rs      # store actions and exit, name and delete flows
├── tests.rs        # file effect tests
└── view.rs, view/  # Render; cells, table, profile_list, confirm, footer

usage/mod.rs         # UsageView, state, refreshes and public API
usage/
├── credentials.rs  # auth.json → cards and requests; key resolution
├── fetch.rs        # usage HTTP requests
├── stats.rs        # session files: walking, reading, cache
└── view.rs, view/  # Render; subscription, stats

settings/mod.rs      # SettingsView: state, loading, page navigation
settings/
├── events.rs       # SettingsEvent, what the workspace handles
├── view.rs         # Render: header, category rail, page body
├── navigation.rs   # SettingsPage (the ten categories), search, rail and compact picker
├── pages/          # one file per category, composing the sections below
├── services/       # blocking work off the UI thread: snapshot load, upgrades
├── layout.rs       # row, section, or_dash
├── snapshot.rs     # reading the configuration and launcher probes
├── claude.rs       # Claude Code session and bridge plan
├── background.rs   # background subagents policy and Gentle AI section
├── upgrade.rs      # gentle-shell upgrade, its result and the card
├── packages.rs     # install and remove packages
└── notifications.rs, theme.rs, app.rs, models.rs, devices.rs, maestro.rs, music.rs, hydration.rs, agent_ui.rs  # one section each

palette/mod.rs       # PaletteView, actions, events, categories
palette/
├── commands.rs     # screens, panel commands and backend `/` commands
├── sources.rs      # files under the root and local branches
├── rows.rs         # rows and groups for the query and category
├── keyboard.rs     # selection, run row, categories, rename workspace
└── view.rs         # Render

sessions/mod.rs      # SessionsView, SessionsEvent, Scope
sessions/
├── discovery.rs    # sessionDir and .jsonl files per folder or all
├── summary.rs      # lightweight JSONL scan and per-file cache
├── view.rs         # state and actions
├── render.rs       # rows, list and Render
└── tests.rs        # tests with temporary session files

git/mod.rs           # run git, toplevel; re-exports the types callers use
git/
├── snapshot.rs     # changes for the panel and the tree
├── changes.rs      # Changes tab: stage, discard, stash, commit, push
├── refs.rs         # Branches: branches, stash, remote checkout, worktrees (main/current badges, add, remove, prune preview)
├── log.rs          # Git pane: the commits of HEAD, a branch or every ref, total, branches, dirty work tree, upstream, remotes, a command stopped midway
└── ops.rs          # Git pane: fetch, pull, branch, tag, switch, checkout, cherry-pick, revert, reset, reword, remotes, LFS, continue or abort

worktrees/          # mod.rs: worktree creation and safe removal overlays; workspace/worktrees.rs coordinates agent tabs

history/            # mod.rs: HistoryView (a `PaneKind::History` pane, the Git pane), scope, paging, filter, selection and its details, the activity strip's read; ops.rs (actions off the UI thread, the inline prompt, confirmations); avatars.rs (authors' pictures: lookup, disk cache); graph.rs (paints a row's lanes), view.rs (header, toolbar, rows and their menus, details, activity strip, hover card, footer)

genui/              # mod.rs: GenUi (surfaces rebuilt from the transcript, live card vs superseded rows, expanded); extension.rs + gentle-ui.ts (the Pi extension);
                    # diagram.rs: DiagramView (versions, local edits, undo, viewport, pointer and keys, send); view.rs (card, nodes, details, footer, conversation rows); paint.rs (groups, edges, arrowheads)

app_update/mod.rs    # AppUpdate (Global), Status, Problem; check, install, skip, restart
app_update/
├── release.rs      # versions, per-OS asset, release and SHA256SUMS parsing, decision
├── cache.rs        # app-update.json: 6 h cache and skipped version
├── network.rs      # fetch the release, download with sha256 and progress
├── archive.rs      # safe zip and tar.gz extraction; per-OS payload
├── install.rs      # replace the bundle (macOS), the file (Linux) and the running exe (Windows)
└── relaunch.rs     # process that reopens the app on exit

providers/          # mod.rs: types and constructor; login.rs (login helper and flow), list.rs, flow_view.rs, render.rs
onboarding/         # mod.rs: state and API; checks.rs (install plan, tones), install.rs, view.rs
notices/            # mod.rs: Notice, Notices, Origin (pane + its conversation) and Reach; store.rs (push folding per origin, alerts the bell counts, read, limit), bell.rs, panel.rs
memory/             # mod.rs: MemoryView (opens on a MemoryTarget); client.rs (HTTP to Engram), notes.rs (what the Database assistant keeps), view.rs
alerts/             # mod.rs: fire, context_threshold; policy.rs, sound.rs, tones.rs
updates/            # mod.rs: check and skip; cache.rs (launcher config), registry.rs (npm)
workspaces/         # mod.rs: saved model; store.rs (workspaces.json), tests.rs
```

Tabs are `Tab { id, pinned, state }`: `TabState::Unbuilt(SavedTab)` until first shown (`ensure_tab_built`, called by `activate`, the one path that makes a tab the shown one), then `TabState::Built { tree, focused }`. Opening a workspace builds only its active tab; every workspace's tabs exist as unbuilt tabs from launch, so the sidebar, counts, search and menus see one model, and `persistence.rs` `saved_tab` writes an unbuilt tab back unchanged.

The right Files / Changes / Branches sidebar is mounted by `app/integration.rs`. It follows the focused agent pane’s Git worktree, falling back to the exact workspace folder when that is the agent’s cwd or there is no worktree to follow. Within a workspace, a focus change only replaces the sidebar view when the resolved root changes. Switching workspaces still remounts the sidebar; explicitly changing the workspace folder still shows that folder. The worktree list matches each workspace’s agent tabs to the deepest containing worktree using normalized paths. Clicking a row reuses an existing agent tab through the workspace’s focus APIs. The two tab layouts share the linked-worktree label, resolved off-thread and cached per agent cwd. `features/worktrees/` owns the create and remove screens; `workspace/worktrees.rs` opens them, routes Git work off-thread, and uses the existing tab close and startup-prompt paths.

### Database

```text
database/
├── driver.rs, values.rs, store.rs     # a connection's thread, its values as text, saved connections (and what was detached) and passwords
├── screen.rs, view.rs, servers.rs     # the screen, a view per server, switching between them
├── explorer.rs, names.rs, search.rs   # the tree and its menus, what each database holds, searching the code
├── query.rs, script.rs, tabs.rs       # a query, its editor and toolbar; editing.rs and completion.rs change the text
├── functions.rs                       # the functions' panel; functions/ has what it draws (panel.rs) and the parameters of the one just written (filling.rs)
├── status.rs, environment.rs          # the bar under a query, and how a connection's environment looks everywhere
├── results.rs, filter.rs, export.rs   # the grid, whose order is in results/sort.rs; edits.rs keeps the changes to its rows
├── chart.rs                           # the grid's rows as a chart: what is drawn of them; chart/ has the layout (plot.rs) and the controls (view.rs)
├── plan.rs                            # a query's execution plan: its states; plan/ has the diagram, the tab and its sentences
├── diagram.rs, design.rs              # tabs beside the queries that aren't one
├── properties.rs, activity.rs         # two more: a database's page, and the server's sessions; cutting one is in activity/cut.rs
├── library.rs                         # history and favorites
├── memory_project.rs                  # the connection form's choice of a project whose memory the assistant reads
├── anonymize/                         # a copy without its personal data: a page of its own, its five steps, the records of what it makes and what was decided another time
├── agent/                             # the assistant: desk (answers), memory (its notes), shares, mailbox, gentle-database.ts
└── forms/                             # a dialog each; runner.rs is what those that run a script share
```

**The functions a script can call** come from `gentle_core::sql::functions::list`, the only list of the server's. `cards` tells them, and the database's own, in the interface's language; a search reads the words of both languages. Their Spanish is in `i18n/es/database_functions.rs`. The editor has no snippets, so `Gaps` follows each edit (`InputEditsEvent`) to know where the parameters are, and what changes outside the one being filled ends it. Writing one is a single replacement, and so one step of undo. The database's own come with the read that completes names (`names.rs`), not with one of their own.

**The grid's rows and columns** are seen filtered, sorted (a click on a header: ascending, descending, the result's own order) and moved (dragging a header), in memory and until the query runs again. The kit counts them as they are seen; values, types and changes go by their place in the result. `Grid::row` and `Grid::data_column` go from one to the other, `Grid::find` and `Grid::view_column` back, and nothing else converts them: a wrong column would be written to the database. The order can change between a frame and a click on it, so what the pointer does (select, open, a menu) is for the row and column that were painted there (`Painted`), and nothing if they are gone. Copies, exports and what is shared have the order that is seen, and the script that writes the changes has the result's. Sorting uses the values the result had, so a row stays where it is while it is typed in.

**A result's chart** (`chart.rs`) is of what the grid shows, as its copies and exports are: the rows its filter leaves, with the changes not written yet, and its caption says both. Order doesn't count: sorting rows or moving columns neither changes the choice nor works it out again. What the app picks by itself (`gentle_core::sql::chart`) is from the whole result, so that looking for rows doesn't turn bars into a line. The person's choice stays with its result, and passes to the next run's result in the same place if it has the same columns. It is worked out on a background thread, and only when the rows, the changes or the choice are others; `Plot` is laid out again only for another size. Of horizontal bars only the rows in sight are drawn, and of a line, or of bars thinner than a pixel, its outline.

The plot is a list of shapes, painted in the window (`paint`) or written as SVG and rasterized for the image to copy or save (`svg`): both are the same picture. It isn't generative UI's painter (`genui/chart.rs`), which goes with its panels' tweens and hit-testing, always starts from values with no gaps and has no horizontal bars. What both need, the axis, is shared in `gentle_core::genui::chart::Axis`.

**The results pane** can be hidden, in each query (`Query::results_hidden`), which leaves its height to the editor. What needs it to be seen shows it again: a run, a plan, an error and a question about changes to rows that would be lost.

**Two ways of running.** A query's script is the person's: it runs on the query's connection and goes on after an error, as in Management Studio. A form's script is the app's: it runs on a connection of the form's own and stops at the first error.

**An anonymized copy** ([ADR-0013](adr/0013-anonymized-copies.md)) is driven by `sql::anonymize::run::Run`, which says each step and never connects. `anonymize/work.rs` (`Hands`) does a step on a connection of the page's own, in the database the batch asks for, and gives back its rows or an error by its number; `mod.rs` goes between both and the person, and `records.rs` writes what is about to be made before it is. The page is an entity of its own, so a run goes on with its tab hidden. The samples live only in its `Run`: they are read from there each time they are drawn, and go when the run ends or the tab closes. Nothing of the page is in a query, so the assistant, which only reads queries, doesn't see it. A cut run is never cleaned by itself: closing its tab, disconnecting and quitting ask (`remains.rs`), the last two again if another run began meanwhile, and on each connection the records left by an app that died are looked for on that server.
**The server's activity** (`activity.rs`) asks one thing at a time on a connection of its own, in `master`. Drawing is what makes it ask: a timer only marks the page as due, and an element of the page, which runs only when the page is drawn, looks if it is. So a page behind another tab, server or workspace asks nothing and no list of ways of being hidden has to be kept. Each question of a look waits to be drawn too: hidden halfway, the one already sent is answered and the rest wait. Only the script that cuts a session goes as soon as the person says so, through the connection that showed it or not at all. The next look waits 5 s after an answer, twice as long (up to a minute) after each one that failed or took more than 2 s, and none starts while the question before cutting is open. That question keeps the session as it was on the page: a look that ends meanwhile can't put another in its place, and the script (`Session::kill_script`) checks the login time again on the server, and answers when it found nobody. What was cut is asked about every 2 s until it is gone, also while the page is paused.

**A database's page** (`properties.rs`) asks its parts one by one on a short connection in `master`, and each has its own state (`Slot`): one that fails, or isn't allowed (`Part`), takes only its place. A form that changed the server marks the pages as due, and each is read again when it is seen.

**Execution plans** are asked on the query's own connection, the estimated ones too: only there do its temporary tables, its `SET` options and its current database exist, and a second connection would wait for what an open transaction of the first one blocks. The price is a session that could be left planning, so the driver (`ask_for_plans`, `stop_plans`) doesn't trust the switch:

1. It asks a harmless query first. If no row comes back (`NOEXEC`, `PARSEONLY`), the plan is refused and the session stays as it is, with its transaction. After `SET SHOWPLAN_XML ON` it asks it again. Only if its plan comes back, and not its row, is the script sent. Otherwise nothing of it is.
2. The switch goes again before each batch, because a batch of the script can turn it off. The server takes that statement only alone in its batch, so nothing else can run with it.
3. At the end, after an error or a stop too, it turns off both `SHOWPLAN_XML` and `STATISTICS XML`, goes back to the database it was in (the server follows a `USE` even when it only plans it) and asks the harmless query again. If its row doesn't come back, and alone, the connection is closed. The row says the database too: if it isn't the one before, the person is told.

A result is a plan only if its column has the server's name for one and its text is a `ShowPlanXML`. What the server says while it only plans goes with the plan, not with the last script's messages.

An actual plan goes the same way with `STATISTICS XML`: without the permission the harmless query fails before the script runs. The plans' result sets never reach the grid, the counts or the history. A run keeps 500 plans or 32 MB. `gentle_core::sql::plan` reads them.

**Writing rows, a table's design or an import** asks for more, because an error doesn't prove that nothing was written (a trigger's `RAISERROR` stops nothing, and `COMMIT` follows):

1. The connection has to open in the expected database, or nothing runs.
2. All the changes go in one transaction, which refuses a session that already has one open.
3. The script ends by printing `rows::WRITTEN`. Only that line counts as success. Without it, the screen says that nothing was written only when that is certain, and otherwise that it isn't known.

An import is sent in batches, so its form shows a shortened script, and says so.

## Data flow

```mermaid
flowchart LR
    Input["UI or RPC event"] --> Update["Update state"]
    Update --> State["New state"]
    Update --> Effect["Required effect"]
    Effect --> Adapter["RPC, file, Git or system"]
    Adapter --> Result["Result event"]
    Result --> Update
    State --> View["GPUI render"]
```

Effects must not hide state changes. Results return to the feature so it decides how to represent them.

## Dependency rules

1. `pi-rpc` **does not depend** on `app` or GPUI.
2. `app` may depend on `pi-rpc` and `core`; the reverse direction is forbidden.
3. `core` **does not depend** on anything in the project (`app`, `pi-rpc`), nor on GPUI, the filesystem, processes, the clock or system APIs.
4. A feature consumes another through its public API; it does not access its private modules.
5. Shared UI code contains no business rules and knows nothing about specific features.
6. Integration with the operating system, processes and files stays at the edges.
7. Types stay private unless they are part of a real contract between modules.
8. No trait is introduced until there is a boundary that needs substitution, several implementations, or a test that cannot be solved with a pure function.
9. Splitting a file by size is not enough: each extracted module must have a nameable, cohesive responsibility.
10. Every refactor preserves behavior. When behavior is not covered, add a relevant characterization test first.

## Testing strategy

- **Pure logic:** unit tests for transitions, precedence, limits and errors.
- **Parsers and protocol:** representative inputs, incomplete data and invalid records.
- **Integrations:** tests at the edge, or a smoke test that runs the real path.
- **UI:** test state and observable decisions; don't test that a function merely delegates or copies fields.

Before completing a stage, run formatting, tests, Clippy and a smoke test of the modified path. If the environment does not allow a check, document it explicitly; don't assume it passed.

## How to add a feature

1. Find the feature that owns the behavior.
2. Put state, events and view there while they stay cohesive.
3. Extract pure logic into its own module when it can be tested without GPUI or IO.
4. Use `pi-rpc` or a platform module for external effects; don't duplicate the transport or system detection.
5. Expose from `mod.rs` only what other modules consume.
6. Add tests that cover behavior prone to regression.
7. Update this document or create an ADR if a boundary or a dependency rule changes.

## Related decisions

- [ADR-0001: Modular monolith by feature](adr/0001-modular-monolith.md)
- [ADR-0002: Incremental pure core](adr/0002-incremental-pure-core.md)
- [ADR-0003: Behavior-preserving refactors](adr/0003-behavior-preserving-refactors.md)
- [ADR-0004: Draw Mermaid diagrams with merman's CLI, downloaded on demand](adr/0004-native-mermaid-rendering.md)
