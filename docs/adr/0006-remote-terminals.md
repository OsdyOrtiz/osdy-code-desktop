# ADR-0006: Use the desktop's terminals from the phone

- Status: proposed
- Date: 2026-12-12
- Affects: `features/terminal` (a second reader of the PTY output, a second size source), `features/remote` and `core::remote` (terminal methods and events), `features/workspace` (terminal panes in the inventory), and Osdy Code Go
- Revisits: [ADR-0005](0005-remote-access-over-tailscale.md), which left terminals out of v1

## Context

ADR-0005 lists "files, Git and terminals" under "Not in v1". The phone now follows agents, answers their dialogs, browses folders and uploads files; what it still can't do is run a command the agent isn't running. The owner wants to use the computer's terminal from the phone: open a new one, or pick up one already open on the desktop, type, and see its output live.

What exists today:

- A terminal pane is `TerminalView` in `features/terminal`: the user's login shell (or the project backend's) in a PTY, driven by `alacritty_terminal`'s `EventLoop`, which reads the PTY and feeds a `Term` grid that GPUI paints.
- `alacritty_terminal` 0.26 takes the PTY as any type implementing its public `EventedReadWrite`, `EventedPty` and `OnResize` traits, and exposes the grid (`Term::grid`) and its modes (`Term::mode`).
- The remote protocol already ships every frame as JSON over one authenticated WebSocket per phone, with a 1 MiB frame cap and a 10-second stall limit.
- The phone has a WebView (`react-native-webview`) where a terminal emulator (xterm.js) can run offline.

## Decision

### The phone uses real desktop panes

A terminal the phone opens is a normal terminal tab on the desktop, visible there; the phone can also attach to a terminal pane the user opened on the desktop. There are no hidden, phone-only shells: what the phone does, the desktop shows.

Terminal panes join the inventory: each `Tab` lists its terminals next to its agents, and `agents_changed` reports them opening, closing or changing title.

### Output: a snapshot, then raw bytes

Attaching returns a **snapshot** built from the `Term` grid: ANSI text that, written into an empty emulator of the same size, redraws the screen, a bounded part of its scrollback, the cursor and the modes the phone's emulator needs (alternate screen, cursor visibility, application cursor keys, bracketed paste). After it, the phone receives the PTY's **raw bytes** as the desktop reads them.

To get those bytes without touching `alacritty_terminal`, the PTY handed to `EventLoop` is wrapped in a type that implements the same traits and copies what its reader returns to the terminal's attached connections. Every terminal pane gets the wrapper, so any of them can be attached later.

Each output frame carries the byte offset of its first byte. A gap, or a phone too slow to keep up, is recovered by attaching again and receiving a fresh snapshot, as `subscribe` does for conversations: there is no unbounded replay.

### Size: the last one who used it

A terminal has one size. Attaching, resizing or typing from the phone applies the phone's size; using the pane on the desktop (a key or a layout change) applies the desktop's. The other side learns the new size from a `term_size` event (the phone) or a repaint (the desktop).

### Lifetime: connections attach, they don't own

Attachments belong to a connection. Closing the connection, losing the tailnet or revoking the device detaches; the terminal keeps running until its shell exits or someone closes it, here or on the desktop. Closing from the phone closes the pane, as ⌘W does.

### Who may do it

A shell has the user's full privileges, far beyond the agents' permission modes. The desktop serves terminals to any authenticated device, the same gate as every other method: the device token stays the server-side boundary, and revoking the device ends its access at once. The phone asks for biometrics before opening or attaching to a terminal, as it does before YOLO and Super Yolo. This is a deliberate choice by the owner for a tool his team uses; there is no per-device terminal switch on the desktop.

## Consequences

- A stolen device token now grants a shell, not just agent control. Revoking the device remains the answer; `security.md` says so.
- Every terminal pays a copy of its output into a per-connection queue only while some connection is attached; with none attached the wrapper only passes bytes through.
- A terminal shared by two sizes redraws when the owner of the size changes; full-screen programs (`vim`, `htop`) repaint, plain output reflows as the shell does.
- Terminals whose shell runs on a project backend (`wsl.exe`, `ssh`) work the same way: the wrapper sees the bytes the local PTY carries.

## Not now

- Several phones typing into the same terminal at once with separate sizes (the last one wins).
- Uploading or downloading files through the terminal.
- A per-device switch or an allowlist of commands.
