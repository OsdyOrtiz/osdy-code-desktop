# Security of contributions

Anyone can open a pull request, and what gets merged ends up on users' machines: the app runs agents, starts processes, reads configuration and replaces itself on update. This page covers how a PR is kept from carrying malicious or vulnerable code: what runs automatically, what the reviewer does, and the repository settings that make both binding.

No tool detects malicious code reliably. The checks narrow down what a person must read; **a maintainer's review is the control**, and the repository settings make sure nothing reaches `main` or a release without it.

## Where an attacker would aim

| Target | How | What stops it |
| --- | --- | --- |
| Users, through the app | Code that sends data out, runs commands, or weakens the updater | Code Owners review |
| Users, through a dependency | A new or bumped crate (typosquatting, a hijacked version, a git source) | Review of `Cargo.lock` |
| Contributors and CI, at build time | A `build.rs` or proc macro runs on every machine that compiles | Code Owners on `build.rs`/`Cargo.*`; outside contributors' workflows need approval |
| CI, to steal or publish | Workflow changes, script injection, `pull_request_target` | Read-only token, no secrets on PRs, Code Owners on `.github/` |
| Releases | Pushing a `v*` tag publishes binaries that installed apps update to | Tag ruleset: only maintainers create `v*` tags |
| Reviewers' eyes | Hidden Unicode that makes code read differently than it compiles | Review of the diff |
| This computer, through the remote bridge | A phone, tailnet peer, on the local network route any device on that network or, on the internet route, the relay or whoever reaches it, that runs agents' commands remotely (Osdy Code Go) | Off by default; listens on one address only, the Tailscale one or, when the user picks that route, the private local network one; a paired device's token (only its SHA-256 is stored) or a one-time pairing code; revoking a device refuses it at its next `hello` ([ADR-0005](adr/0005-remote-access-over-tailscale.md)). A paired device can also use the desktop's terminals, a shell with the user's privileges: the token is the only desktop-side gate (the phone adds biometrics), so a lost phone is revoked at once ([ADR-0006](adr/0006-remote-terminals.md)). The local network route is unencrypted `ws://`: anyone who captures its traffic gets the token, and with it that shell, until the device is revoked. It is opt-in, and the page warns to use it only on a trusted network ([ADR-0008](adr/0008-local-network-access.md)). On the internet route nothing listens: the desktop connects out to a relay it doesn't trust, inside Noise, and a token works only with the paired phone's keys. The relay and its operator see IP addresses, times and sizes; the relay key only allows using the relay ([ADR-0010](adr/0010-internet-relay-on-cloudflare.md)) |
| Databases, through the Database screen | A stolen password, a server that isn't the real one, a script run on the wrong server | Passwords only in the system's credential store, each tied to its user and server, and masked in the scripts the forms show; encryption on and the certificate checked unless the person turns it off for one connection; the editor asks before a script that drops or truncates something, restores a database or cuts people off from one, or deletes or updates without `WHERE` (temporary tables aside), and on a connection marked as production before anything that isn't only reading; restoring over a database needs its name typed; closing with a transaction open asks (a help against slips, not a limit: that is the server's permissions); phones and ordinary agents have no access ([ADR-0011](adr/0011-native-sql-server-client.md)) |
| Databases' contents, through the assistant | Data sent to the model's provider, or text in a database or a script that gives the model orders | Five tools and none runs SQL; Pi started without Gentle Shell's launcher, which adds extensions, unable to install packages, and with no shell, files, MCP, skills, templates, instruction files or other extensions; rows and messages only after **Share**, for one result as its filter leaves it, or one run; short notes between chats, saved by the app in an Engram project of their own, each shown with Undo, without announced passwords nor exact shared values, and given only on their database; another project's memory only if chosen; its conversations are the user's only and not given to a phone's file requests. Anything in the editor is read without it, data included. Not an operating system sandbox ([ADR-0012](adr/0012-isolated-database-assistant.md)) |
| Databases' contents, through files | A script generated with data, a CSV or a workbook carries real rows out of the server's permissions | The form warns before writing data. The files are ordinary ones where the person chose: neither encrypted nor removed. The Excel export writes text as text, never as a formula; the CSV leaves values as they are, so a spreadsheet may take one that starts with `=` as a formula |
| Databases' contents, through an anonymized copy | Real data left in the copy and nobody knows; a temporary database with all of it, forgotten; a real value in a log, the history or the assistant | The copy is a new database that only has what the app wrote on purpose, and no column is copied without a decision; one that looks personal, or that the app can't tell, and is left as it is, is told and has to be marked in the review; real values are looked for in what stays before it exists, each finding is to be marked as read, and a fixed text that is a known real value stops it. At the end, before opening it, only the columns that changed are looked at for original values, and the rows are counted and compared with the expected ones, without how many times an equal one is repeated. It says "no matches in what was looked at", never that there is no real data, with what it doesn't guarantee. The temporary one is closed to all but administrators and its owners, proved before it is dropped, and recorded (names, numbers and times, 0600) so that it is found if the app dies, also under another name; when it can't be known whether it is there, that is said and the record stays. Samples, three values per column, are only in the page's memory; the server's messages, which may quote a value, are only drawn there; the history, the report and the record never have one. What was decided can be saved for the next time: names and types of columns, what is done with each and the day, 0600, under a digest of the server's and the database's names; never a value, nor the fixed texts the person wrote, nor the marks of the review, which are asked again. It isn't read over 4 MB, with another version or without a date. Its script is only read in the page, and can't be taken to an editor. Known gaps: who can be recognized by amounts, dates or city; a surname alone in a text; the server's disk, `tempdb` and audits; the backup itself ([ADR-0013](adr/0013-anonymized-copies.md)) |
| This computer, through an imported spreadsheet | A file made to exhaust memory | Limits checked while reading: 256 MB, 512 MB once unzipped, 20 million cells, 512 MB of text. Formulas aren't calculated: only the result saved in the file is read. Known gap: an `.xls` that repeats a long text in millions of cells can still exhaust the memory |

## External manual browser

The app controls the browser over a pair of Chrome DevTools Protocol (CDP) pipes, not a network port. Chrome inherits only its two pipe ends (plus standard input, output and error directed to `/dev/null` on macOS and Linux).

A brief inheritance window is accepted. On macOS, a process the app spawns concurrently between `pipe()` and setting close-on-exec could inherit a pipe end; the agent's RPC stdio pipes have the same exposure.

The manual browser's own profile does not upgrade or warn about plain `http://` pages (`--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable`), so manuals can document internal apps without HTTPS. Pages there load over HTTP exactly as their links say; the user's everyday browser profile is not affected.

On Windows the app starts a hidden broker process. The broker creates the CDP pipes, launches Chrome with a handle allowlist, and relays the bytes over its own stdin and stdout. Only the broker ever holds inheritable CDP pipe handles, and it spawns no other children. Chrome is created inside the broker's kill-on-close job, so it never runs outside it. The job ends Chrome and its descendants when the broker exits, even if the app has to terminate the broker. Rust's standard library creates the broker's stdio pipes under its spawn lock, with the same inheritance exposure as the agent's RPC stdio pipes.

## Automatic checks

The repository runs no automated security scanning for now (it is a personal project with a few users): no `cargo-deny`, dependency review, `zizmor` or risk report. CI only builds and tests.

Also enforced in the workflows:

- Every workflow runs with `permissions: contents: read` unless a job needs more: `release` writes, only on tags, and `issue-claims` writes issues (assignees, labels, comments) for `/take` and `/drop`, without checking out or running code.
- PRs use `pull_request`, never `pull_request_target`: a fork's code gets no secrets and a read-only token.
- Actions are pinned to a commit SHA (a moved tag can't change what runs); they are updated by hand.
- `actions/checkout` runs with `persist-credentials: false`, so later steps can't reuse the token.

These checks run code from the PR itself, so a PR that edits `.github/` can also weaken them. That is why `.github/` has Code Owners and why a reviewer reads workflow changes before approving the run.

## Reviewing a pull request

1. **Before approving the workflow run** of a first-time or outside contributor, skim the diff: anything under `.github/`, a `build.rs`, a new dependency or a script runs on CI as soon as you approve.
2. **Dependencies**: for each new crate in `Cargo.lock`, check the name (typosquats: `serde_jsom`), the owner and download count on crates.io, and that it's needed. A bump of a crate the PR doesn't mention needs a reason. `cargo tree -i <crate>` shows who pulls it in.
3. **Processes, network, files**: a new URL, a `Command::new`, or a read outside the app's data dir must match what the PR says it does. Data leaving the machine needs an explicit reason.
4. **Binaries** (images, fonts, archives) aren't reviewable in the diff; check their origin, or regenerate them yourself (icons: `packaging/icons/generate.sh`).
5. **Obfuscation**: encoded strings, very long lines, code that builds code (`include_bytes!` of something new, `eval` in scripts) without a clear reason are reasons to reject.
6. When in doubt, ask for the change to be split, or close the PR. Suspicion of malice goes to [`SECURITY.md`](../SECURITY.md), not to a public comment.

## Repository settings (admins)

Files can't enforce these; an admin of `OsdyOrtiz/osdy-code-desktop` sets them once. Without them, the checks above are advice.

**Settings → Actions → General**

- Fork pull request workflows from outside collaborators: **Require approval for all external contributors**.
- Workflow permissions: **Read repository contents and packages permissions**; leave "Allow GitHub Actions to create and approve pull requests" off.
- Optional: "Require actions to be pinned to a full-length commit SHA".

**Settings → Rules → Rulesets → New branch ruleset** (target: default branch, enforcement: Active):

- Restrict deletions; block force pushes.
- Require a pull request before merging: 1 approval, **Require review from Code Owners**, **Dismiss stale pull request approvals when new commits are pushed**, **Require approval of the most recent reviewable push**, require conversation resolution.
- Require status checks to pass: CI's `test (macos-latest)`, `test (ubuntu-latest)`, `test (windows-latest)`. CI skips PRs that only touch Markdown or `packaging/icons/` (`paths-ignore`), which leaves its required checks pending: such a PR needs a maintainer bypass, or drop the CI checks from the list.
- Bypass list: empty, or only the release maintainers.

**Settings → Rules → Rulesets → New tag ruleset** (target: `v*`): restrict creations, updates and deletions; bypass only the people who publish releases. A `v*` tag publishes binaries that every installed app updates to.

**Settings → Code security**: Dependency graph, Secret scanning with push protection, and **Private vulnerability reporting** (what [`SECURITY.md`](../SECURITY.md) points to).

**Collaborators and organization**: write access only for people who review; require two-factor authentication for the organization. Every owner in [`.github/CODEOWNERS`](../.github/CODEOWNERS) needs write access, or GitHub ignores the line.
