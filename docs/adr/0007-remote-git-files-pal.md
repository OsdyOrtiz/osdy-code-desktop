# ADR-0007: Bring Git, file previews and Pal selection to the phone

- Status: proposed
- Date: 2026-12-13
- Affects: `features/remote`, `core::remote`, the desktop's Git, Files and Pal features, and Osdy Code Go
- Revisits: [ADR-0005](0005-remote-access-over-tailscale.md), which left files and Git out of v1; follows [ADR-0006](0006-remote-terminals.md) for phone-side biometrics

## Context

Osdy Code Go already lists the files below an agent's working folder, shows a compact Git summary, and displays the active desktop Pal. The owner wants to read those files, use the desktop's Git controls, and select a Pal from the phone. The desktop already owns the Git behavior, file viewer and Pal settings. The bridge has an authenticated connection and a 1 MiB frame limit.

## Decision

- **Files:** extend the file tree with a read-only UTF-8 preview. Use the tree's ignore and path rules, including symlink containment, and the viewer's binary check on a bounded prefix. No write, raw binary download or load-anyway override.
- **Pals:** list the same library as the desktop's Pal Studio, even while the live Pal is off. Reuse content-addressed `pal_sprite` chunks for previews. Apply a selection through the same desktop settings update as a library click; don't enable Pals or change any other setting. Keep the live `pal` event about what is on screen, not about the library.
- **Git:** keep the compact Git subscription payload. Add paged reads for the details and one `git_action` with a fixed operation list mapped to desktop functions. Scope it to the agent's worktree; the bridge isn't a Git command line. Reuse the desktop's non-forced worktree removal and prune checks. Use the desktop's suggested destination for new worktrees; custom filesystem destinations stay on the desktop.
- **Authorization:** the desktop still checks the paired token. The phone requires biometrics before sending destructive actions, including discarding work, rewriting history and publishing to a remote. Biometrics are a phone UI gate, not a second desktop credential. Unknown methods on older desktops leave the existing file tree, Pal display and compact Git state usable.

The wire contract, operation mapping and biometric list are in [Remote protocol (v1)](../remote-protocol.md).

## Consequences

- A paired token can read files visible in the agent's tree and perform the documented Git actions using the desktop's Git setup. Revoking the device remains the desktop-side way to remove that access.
- As in the desktop, a Git failure can leave conflicts or partial changes (for example a successful commit followed by a failed push). The phone refreshes the affected view instead of automatically retrying. Git status notifications still use the existing `patch` stream.
- Pages, text prefixes and sprite chunks keep each serialized reply within 1 MiB. A phone can see only part of a large file or patch, and pages may reflect intervening repository or library changes.
