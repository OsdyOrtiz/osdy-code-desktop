# Remote protocol (v1)

The contract between Osdy Code Desktop's remote bridge and Osdy Code Go, the mobile app. Why it looks like this: [ADR-0005](adr/0005-remote-access-over-tailscale.md) and, for the local network, [ADR-0008](adr/0008-local-network-access.md); for the internet route, [ADR-0010](adr/0010-internet-relay-on-cloudflare.md).

> **Draft until the mobile app's first release.** `core::remote`'s tests pin the field lists. Until that release, changes update this document without a new version number.

## Transport

- **Address:** WebSocket at `ws://<desktop-ipv4>:<port>/v1`. `<desktop-ipv4>` is the desktop's address on the route chosen in Configuration → Devices: its Tailscale one (the default), reachable only through the tailnet, or its private local network one, reachable by any device on that network.
- **Internet route:** there is no address to connect to. Phone and desktop both connect out to a relay, and each frame travels as encrypted records inside a Noise channel ([`remote-relay.md`](remote-relay.md)). Methods, events and limits are the same, except that `open_preview` is `unsupported`. Pings and closes, with the codes below, are records of that channel.
- **Encryption:** the protocol has none. Tailscale encrypts its route, and Noise the internet one; on the local network everything, tokens included, travels in clear text.
- **Address changes:** the phone knows only the address in the QR. If the desktop's local network address changes (DHCP) or the user changes the route, the phone has to scan the QR again; reserving the address in the router avoids the first case.
- **Frames:** text frames, each holding one UTF-8 JSON object. At most 1 MiB per frame. A binary frame closes the connection with `1003`.
- **Stalled phone:** a frame that can't reach the phone within 10 seconds drops the connection without a close frame.
- **Turning off or revoking:** closing the affected connections starts immediately, and the server forcibly disconnects them after 2 seconds if the phone hasn't finished closing.
- **First frame:** the phone must send `pair` or `hello` within 10 seconds of connecting, or the desktop closes the connection.
- **Keepalive:** the desktop sends a WebSocket ping every 20 seconds and closes a connection that hasn't answered in 40.

## Pairing QR

```text
osdy-remote://pair?v=1&host=100.101.102.103&port=47615&name=Osdy%E2%80%99s%20MacBook&code=<base64url, 32 bytes>
```

| Field | Meaning |
| --- | --- |
| `v` | Protocol version. |
| `host`, `port` | Where the bridge listens. |
| `name` | The computer's name, shown on the phone. |
| `code` | One-time pairing code: valid for 2 minutes, works once, dies when the QR closes. |

On the internet route the QR is `osdy-remote://relay?…`, with the relay's address and the desktop's keys instead of `host` and `port` ([its fields](remote-relay.md#pairing-qr)).

## Envelope

Phone → desktop, a request:

```json
{"id": "r7", "method": "prompt", "params": {"agentId": "a3", "text": "run the tests"}}
```

Request IDs are strings of at most 256 UTF-8 bytes. A longer ID returns `bad_request` with `id: null`, even before authentication.

Desktop → phone, its response (`id` echoed; `null` when the frame had no usable `id`). Each response carries `result` or `error`, never both:

```json
{"id": "r7", "result": {}}
{"id": "r7", "error": {"code": "not_found", "message": "No agent a3"}}
```

Desktop → phone, an event (no `id`):

```json
{"event": "patch", "data": {"agentId": "a3", "epoch": 2, "from": 41, "items": [], "running": true}}
```

The desktop keeps transcript frames within 1 MiB by omitting older items from a snapshot and replacing an oversized patch with a fitted snapshot in the same epoch.

## Opening a connection

| Method | Params | Result |
| --- | --- | --- |
| `pair` | `protocol: 1`, `code`, `device: {name, platform: "android" \| "ios"}` | `token`, `device: {id}`, `desktop: {name, version}`. The desktop first asks the user on screen. |
| `hello` | `protocol: 1`, `token` | `device: {id}`, `desktop: {name, version}` |

A token works only where its phone was paired. One from the internet route is refused on Tailscale and the local network, and the other way round; on the internet route it also needs that phone's Noise key. Every refusal is the same `4001`.

Once `pair` or `hello` succeeds, the connection is authenticated, and every other method needs that.
After successful `hello` or `pair`, the desktop sends `dialog_opened` for each remotely visible pending dialog in queue order before sending later dialog transitions.

| Close code | When |
| --- | --- |
| `4001` | Unknown or revoked token, or the device was revoked while connected. |
| `4002` | Pairing refused on the desktop, or code expired or already used. |
| `4003` | Unsupported protocol version; the error's `data.supported` lists the versions the desktop speaks. |
| `4008` | No `pair` or `hello` within 10 seconds; a frame arriving later gets no answer. |
| `1003` | The phone sent a binary frame. |

## Requests

| Method | Params | Result | Errors |
| --- | --- | --- | --- |
| `list_agents` | — | `Agents`: `{workspaces: [Workspace], groups: [WorkspaceGroup]}` | `not_ready` |
| `start_tab` | `tabId` | `{agentIds: [string]}`. Builds an existing restored tab, so its agents start; does not create tabs. | `not_found`, `not_ready` |
| `subscribe` | `agentId` | `{}`, then a `snapshot` event | `not_found`, `not_ready` |
| `unsubscribe` | `agentId` | `{}` | — |
| `get_job_output` | `agentId`, `jobId` (non-empty strings, up to 512 UTF-8 bytes each) | `{output: string, truncated?: true}` | `bad_request`, `not_found`, `not_ready`, `unsupported` |
| `cancel_job` | `agentId`, `jobId` (non-empty strings, up to 512 UTF-8 bytes each) | `{}` once the cancel is sent to the agent's Gentle Shell | `bad_request`, `not_found`, `not_ready`, `unsupported` |
| `get_subagent_activity` | `agentId`, `subagentId` (an `Activity.subagents[].id`; non-empty strings, up to 512 UTF-8 bytes each) | `{subagentId, tools: [SubagentTool], truncated?: true}` (see Subagent activity) | `bad_request`, `not_found`, `not_ready`, `unsupported` |
| `prompt` | `agentId`, `text`, `attachments?: [uploadId]` (finished uploads, distinct, at most 8; absent or `[]` sends no attachments) | `{}` once written to the backend, without waiting for its reply. Sends plain text; no desktop `!` shell or native slash commands. While the agent runs, it goes as steer. Attachments go as the desktop composer's do (see Uploads). | `bad_request`, `not_found`, `not_ready` |
| `stop` | `agentId` | `{}` | `not_found`, `not_ready` |
| `answer` | `agentId`, `requestId`, and exactly one of `value: string`, `confirmed: bool`, `cancelled: true` | `{}` once written to the backend. Use `confirmed` for confirm, `value` for select/input/editor, or `cancelled` for any dialog. If writing fails, the dialog stays pending. A desktop-only dialog returns `not_found`. | `not_found`, `stale_request`, `bad_request`, `not_ready` |
| `set_permission_mode` | `agentId`, `mode: "normal" \| "auto" \| "yolo" \| "super-yolo"` | `{mode, persisted}` | `not_found`, `not_ready`, `unsupported` |
| `set_model` | `agentId`, `model` (a `Model.id`), `provider?` (a `Model.provider`; required when several providers offer that id) | `{model: Model}` once the agent switched | `bad_request`, `not_found`, `not_ready` |
| `set_thinking_level` | `agentId`, `level` (one of `Composer.thinkingLevels`) | `{level}` once the agent accepted it | `bad_request`, `not_found`, `not_ready` |
| `compact` | `agentId` | `{}` once the compaction was requested, without waiting for it to end | `not_found`, `not_ready` |
| `switch_account` | `agentId`, `name` (an `Accounts.accounts[].name` or `Accounts.claudeAccounts[].name`) | `{}` once `/osdy-profile <name>` was sent to the agent, without waiting for it to finish; its confirmation arrives as a `dialog_opened`, the new active account in a `patch` | `bad_request`, `not_found`, `not_ready` |
| `account_usage` | `agentId`, `name?` (an `Accounts.accounts[].name`; omitted for every account) | `{}` once the extension ran `/osdy-usage`; the usage arrives in a `patch` | `bad_request`, `not_found`, `not_ready` |
| `usage_stats` | `range?: "all" \| "30d" \| "7d"` (omitted: `"all"`), `refresh?: bool`; omitted `params` mean both defaults | `{subscription: Subscription, stats: Stats}`: what the desktop's Usage & stats screen shows, read from the same sources (see Usage). Answered when ready, without holding up the connection's other traffic. | `bad_request`, `not_ready` |
| `set_review_mode` | `agentId`, `enabled: bool`, `scope: "repository" \| "global"` | `{confirm: {text, token}}` when Gentle Shell asks to confirm first (nothing changed yet), or `{state}` once applied | `bad_request`, `not_found`, `not_ready` |
| `confirm_review_mode` | `agentId`, `token` (from `set_review_mode`'s `confirm`) | `{state}` once applied | `bad_request`, `not_found`, `not_ready` |
| `list_sessions` | `workspaceId`, `cursor?` | `{sessions: [Session], nextCursor?}`: the workspace folder's saved conversations, newest first, up to 50 per page | `bad_request`, `not_found`, `not_ready` |
| `resume_session` | `workspaceId`, `sessionId` | `{tabId, agentIds: [string]}`. Resumes a saved conversation from that workspace folder. Reuses its tab if already open (starting it if restored but unbuilt); otherwise adds an agent tab to the requested workspace. The selected workspace and any existing tab selection are unchanged. In a workspace with no tabs, the resumed tab becomes its only tab. | `not_found`, `not_ready` |
| `new_session` | `workspaceId` | `{tabId, agentIds: [string]}`. Opens a new agent tab in the workspace's folder, as the desktop's New Tab does, and starts its agent with a new conversation. The selected workspace and any existing tab selection are unchanged. In a workspace with no tabs, the new tab becomes its only tab. | `bad_request`, `not_found`, `not_ready` |
| `close_session` | `tabId` (a `Tab.id`) | `{}` once the tab is closed, as the desktop closes a tab from its workspace tab list (see below) | `bad_request`, `not_found`, `not_ready` |
| `create_workspace_group` | `workspaceId: string`, `name: string`, `badge?` (see Workspace groups) | `{groupId: string}`; creates a group in that workspace's window and moves the workspace into it | `bad_request`, `not_found`, `not_ready` |
| `update_workspace_group` | `groupId: string`, `name?: string`, `badge?` (at least one of `name` and `badge`) | `{}` | `bad_request`, `not_found`, `not_ready` |
| `delete_workspace_group` | `groupId: string` | `{}`; leaves any members open and ungrouped | `bad_request`, `not_found`, `not_ready` |
| `move_workspace_to_group` | `workspaceId: string`, `groupId: string \| null` (required; `null` ungroups) | `{}` | `bad_request`, `not_found`, `not_ready` |
| `get_profiles` | `agentId` | `Profiles`: the agent's model profiles as the desktop's Profiles screen (`/gentle:profiles`) shows them for that agent's tab (see Model profiles) | `bad_request`, `not_found`, `not_ready` |
| `profile_action` | `agentId`, `op`, and that operation's params (see Model profiles) | `{state: Profiles, message?, confirm?: {text, token}, export?: {fileName, text}}` | `bad_request`, `not_found`, `not_ready` |
| `pal_sprite` | `sprite` (a current `Pal.sprite` or a catalog `preview.sprite`), `offset` (bytes already received, below the sheet's size) | `{data, offset, total, mime}`: up to 524288 bytes of a Pal's spritesheet from `offset`, base64 in `data` (see Pal) | `bad_request`, `not_found` |
| `list_pals` | `cursor?` | `{pals: [PalChoice], selectedId: string \| null, nextCursor?, truncated?: true}` (see Pal) | `bad_request`, `not_ready` |
| `select_pal` | `palId` (a `PalChoice.id`) | `{selectedId: string}` once applied to the desktop's settings | `bad_request`, `not_found`, `not_ready` |
| `transcript_image` | `agentId`, exactly one of `image` (an `ImageRef.id`) or `src` (a Markdown image's source), `offset` (bytes already received, below the image's size) | `{data, offset, total, mime}`: up to 524288 bytes of the image from `offset`, base64 in `data` (see Images) | `bad_request`, `not_found`, `not_ready` |
| `register_push` | Required `expoToken: string \| null` (`null` stops pushes); optional `language: "es" \| "en"` | `{}` | `bad_request`, `not_ready` |
| `list_dir` | `agentId`, `path` (relative to the agent's `cwd`; `""` is the `cwd` itself) | `{entries: [Entry], truncated?: true}` | `bad_request`, `not_found`, `not_ready` |
| `read_file` | `agentId`, `path` (relative to the agent's `cwd`) | `FilePreview`: text prefix or binary notice, with size (see Files) | `bad_request`, `not_found`, `not_ready` |
| `git_status` | `agentId`, `cursor?`, `limit?` | `{head: GitHead, entries: [GitPath], inProgress: GitOperation \| null, lfs: bool, nextCursor?, truncated?: true}` (see Git) | `bad_request`, `not_found`, `not_ready` |
| `git_diff` | `agentId`, `path`, `mode: "head" \| "staged" \| "unstaged" \| "commit"`, `commit?` (required only for `"commit"`) | `{kind: "text", patch: string, truncated?: true}` or `{kind: "binary"}` | `bad_request`, `not_found`, `not_ready` |
| `git_log` | `agentId`, `scope?: "head" \| "branch" \| "all"`, `branch?` (required only for `"branch"`), `mode?: "full" \| "first_parent"`, `cursor?`, `limit?` | `{scope, branch?, total, commits: [GitCommit], nextCursor?, truncated?: true}` | `bad_request`, `not_found`, `not_ready` |
| `git_commit` | `agentId`, `commit?` (omitted: HEAD), `cursor?`, `limit?` | `{hash, message, files: [GitCommitFile], nextCursor?, truncated?: true}` | `bad_request`, `not_found`, `not_ready` |
| `git_refs` | `agentId`, `kind: "branches" \| "remote_branches" \| "tags" \| "remotes" \| "stashes" \| "worktrees" \| "submodules" \| "worktree_prune"`, `cursor?`, `limit?` | `{kind, entries: [row for kind], nextCursor?, truncated?: true}` | `bad_request`, `not_found`, `not_ready` |
| `git_action` | `agentId`, `op`, and that operation's params (see Git) | `{}`, or the op-specific result below, once the desktop finishes | `bad_request`, `not_found`, `not_ready`, `unsupported`, `git_failed`, `git_conflict` |
| `engram_memories` | `agentId`, `scope: "project" \| "all"`, `query?` (at most 512 UTF-8 bytes), `limit?` (1–1000, default 60) | `{project: string \| null, items: [Memory], more?: true}`: the desktop's Memory screen list for the agent's project or every project (see Engram) | `bad_request`, `not_found`, `not_ready` |
| `engram_memory` | `agentId`, `id` (a positive integer, a `Memory.id`) | `Memory` with `content` (see Engram) | `bad_request`, `not_found`, `not_ready` |
| `engram_sync` | `agentId` | `SyncDone`: runs `engram sync` in the agent's folder, as the Memory screen's Sync does (see Engram) | `bad_request`, `not_found`, `not_ready` |
| `engram_unignore` | `agentId` | `SyncDone`: the Memory screen's Stop ignoring for the agent's folder (see Engram) | `bad_request`, `not_found`, `not_ready` |
| `list_previews` | `agentId` | `{previews: [Preview]}`: the local dev servers the agent started, newest first, at most 16 (see Previews) | `bad_request`, `not_found`, `not_ready` |
| `open_preview` | `agentId`, `previewId` (a `Preview.id`) | `{url}`: a one-time link to that dev server through the desktop, for the phone's system browser (see Previews) | `bad_request`, `not_found`, `not_ready`, `unsupported` (internet route) |
| `genui_surfaces` | `agentId`, `id?` (a `Surface.id`: only that surface) | `{surfaces: [Surface]}`: the agent's generative UI surfaces at their current version, as the desktop holds them (see Generative UI) | `bad_request`, `not_found`, `not_ready` |
| `genui_event` | `agentId`, `id` (a `Surface.id`), `version` (the surface version the edits are based on), `changes: [any]`, `summary: [string] \| string`, `spec: object`, `note?: string` | `{ok: true, current: Surface}` or `{ok: false, error}`: the extension's answer to the user's edits, sent as the desktop's own surfaces send them (see Generative UI) | `bad_request`, `not_found`, `not_ready`, `unsupported` |
| `upload_begin` | `agentId`, `name` (the file's name on the phone), `size` (bytes, at most 104857600) | `{uploadId, chunkSize}` (`chunkSize`: most decoded bytes per chunk, 524288) | `bad_request`, `not_ready` |
| `upload_chunk` | `uploadId`, `offset` (bytes received so far), `data` (base64, at most `chunkSize` bytes decoded) | `{received}` (bytes received so far) | `bad_request`, `not_found`, `not_ready` |
| `upload_end` | `uploadId` | `{kind: "image" \| "file", name, size}` | `bad_request`, `not_found`, `not_ready` |
| `upload_cancel` | `uploadId` | `{}`; the upload and its bytes are removed | `bad_request`, `not_found` |
| `term_open` | `workspaceId`, `cols`, `rows` | `{terminal: Terminal}`: a new terminal tab (see Terminals) | `bad_request`, `not_found`, `not_ready` |
| `term_attach` | `terminalId`, `cols`, `rows` | `{offset, snapshot}` | `bad_request`, `not_found` |
| `term_input` | `terminalId`, `data` | `{}` | `bad_request`, `not_found` |
| `term_resize` | `terminalId`, `cols`, `rows` | `{}` | `bad_request`, `not_found` |
| `term_detach` | `terminalId` | `{}` | `not_found` |
| `term_close` | `terminalId` | `{}` | `not_found` |

An omitted `expoToken` is a `bad_request`. An omitted or unrecognized `language` defaults to English, so older phones that omit it still get English. The phone re-sends `register_push` with its Expo token and selected `language` when the user changes language. If the desktop can't save the registration, it returns `not_ready`. The request changes only the authenticated device's registration.

Omit `cursor` for the first page of `list_sessions`. Pass `nextCursor` back unchanged for the next page; it is absent on the last page. A cursor is an opaque offset, not a snapshot: the listing can change between requests. A cursor must be a string if present; `null`, an invalid string, or an out-of-range cursor returns `bad_request`. A page that cannot fit the frame limit returns `not_ready`.

Subscriptions belong to the authenticated connection. After `unsubscribe`, the connection stops receiving transcript and activity updates for that agent. Reconnecting requires subscribing again.

`get_job_output` requires authentication but not a subscription. It reads that agent's own job through Gentle Shell's bounded `get_job_output` call, not from a path supplied by the phone. The response is plain text (terminal control sequences already stripped by Gentle Shell), with at most the last 20 lines and 16 KiB kept from the end at a UTF-8 boundary. `truncated` is present when Gentle Shell or the bridge cut the output. A known job with no output returns an empty string; an unknown agent or a job the backend can't find returns `not_found`. An unavailable or busy backend returns `not_ready`; a backend that doesn't offer job output returns `unsupported`. Subagent threads are not a plain output tail; `get_subagent_activity` exposes only their redacted tool steps (see Subagent activity).

`cancel_job` stops one of the agent's background jobs (a dev server started with `npm run dev`, `dotnet run`…) as the desktop's job row does, through Gentle Shell's `cancel_job`. It needs authentication but not a subscription. The response comes once the cancel is sent, without waiting for the job to end: the job's new status arrives in the agent's `activity.jobs`, as it reaches the desktop's list. An unknown agent returns `not_found`; an agent that isn't ready returns `not_ready`; an agent whose Gentle Shell doesn't offer `cancel_job` returns `unsupported`. A job Gentle Shell can't find shows only on the desktop, as for its own button.

```json
{"id":"r8","method":"get_job_output","params":{"agentId":"a3","jobId":"job-7"}}
{"id":"r8","result":{"output":"Compiling…\nFinished","truncated":true}}
```

**Subagent activity.** `get_subagent_activity` requires authentication but not a subscription. It is an on-demand, one-shot read: the phone asks when the person opens a subagent's detail, and the desktop never polls for it, never calls a model and never changes what its own Activity tab shows. The desktop answers only for a `subagentId` that the agent's current `activity.subagents` lists (the same helpers the desktop's Activity tab shows for that session); any other id, an unknown agent, or a helper Gentle Shell no longer holds returns `not_found`. It reads the helper's thread through Gentle Shell's bounded `get_subagent_thread` call, checks that the answer is for the requested id and for the request in flight (an answer for another helper, a malformed answer, a timeout, or one arriving after the session or conversation changed returns `not_ready`, never another helper's steps), and keeps only its tool steps, oldest first, at most the last 40. Each step is reduced to its category and state (`SubagentTool`); no tool name, arguments, output, text, thinking, note, log or error message leaves the desktop. `truncated` is present when steps were left out (more than 40, or Gentle Shell evicted or withheld older items). An agent that isn't ready, or whose read slot is busy, returns `not_ready`; a backend without `get_subagent_thread` returns `unsupported`. To see newer steps the phone asks again, for example when `activity` changes.

```json
{"id":"r9","method":"get_subagent_activity","params":{"agentId":"a3","subagentId":"task-2"}}
{"id":"r9","result":{"subagentId":"task-2","tools":[{"kind":"read","state":"done"},{"kind":"command","state":"error"},{"kind":"other","state":"running"}]}}
```

`list_dir` is read-only, requires authentication but not a subscription, and lists one folder level like the desktop's file tree: folders first, then files, each case-insensitively by name. Hidden files are listed; entries ignored by `.gitignore` (including those of parent folders), `.git/info/exclude`, the global git excludes or `.ignore` are not. `.git` entries are hidden regardless of case. A symlink to a folder lists as a `dir`. At most the first 500 entries are sent; `truncated` is present when more were left out. `path` uses `/` between folder names, with no leading or trailing `/`, no empty, `.` or `..` names, and no absolute or drive path; any of those returns `bad_request`. A path that doesn't name a listed folder inside the agent's `cwd` (missing, a file, ignored, a `.git` component regardless of case, or a symlink resolving outside the `cwd`) returns `not_found`. The same error applies to paths resolving inside the repository's Git directory, shared Git directory or the desktop app's own data folder (which isn't listed either), unknown agents, and missing `cwd` folders. A listing that cannot fit the frame limit returns `not_ready`.

```json
{"id":"r9","method":"list_dir","params":{"agentId":"a3","path":"crates/core"}}
{"id":"r9","result":{"entries":[{"name":"src","kind":"dir"},{"name":"Cargo.toml","kind":"file"}]}}
{"id":"r10","method":"list_dir","params":{"agentId":"a3","path":"../secrets"}}
{"id":"r10","error":{"code":"bad_request","message":"path must be relative to the agent's folder, without empty, . or .. names"}}
```

`set_model`, `set_thinking_level` and `compact` work like the desktop's model picker, effort slider and context ring, and need authentication but not a subscription. `model`, `provider` and `level` are non-empty strings of at most 512 UTF-8 bytes. `set_model` accepts only a model of the agent's current `Composer.models` list (the desktop's available models), and `set_thinking_level` only a level of the current model's `thinkingLevels`; anything else, including a level for a model without `thinkingLevels` or a model id offered by several providers without `provider`, returns `bad_request`. Choosing the model or level already selected returns it without asking the agent. If the agent refuses or fails the change, the response is `not_ready` and the selection stays as it was, so the phone reverts its optimistic change. A model change can change the thinking levels and the level; the new values arrive in the next `patch`. `compact` returns `not_ready` while a compaction is already running; its progress and result arrive as `Composer.compacting` and conversation items.

```json
{"id":"m1","method":"set_model","params":{"agentId":"a3","model":"claude-sonnet-4-5","provider":"anthropic"}}
{"id":"m1","result":{"model":{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5","provider":"anthropic"}}}
{"id":"t1","method":"set_thinking_level","params":{"agentId":"a3","level":"high"}}
{"id":"t1","result":{"level":"high"}}
{"id":"t2","method":"set_thinking_level","params":{"agentId":"a3","level":"max"}}
{"id":"t2","error":{"code":"bad_request","message":"The model does not support the thinking level \"max\""}}
{"id":"c1","method":"compact","params":{"agentId":"a3"}}
{"id":"c1","result":{}}
```

`switch_account` and `account_usage` work like the desktop's Codex accounts picker, through the osdy-gentle extension's own commands, and need authentication but not a subscription. `name` is a non-empty string of at most 512 UTF-8 bytes and must be exactly the `name` of a row in the agent's current `accounts` or `claudeAccounts` (account names are unique across both; a Claude row switches the Claude credential through the same command, as the desktop picker does); an unknown name, or a row whose name the feed cut or that holds a line break, returns `bad_request` and nothing is sent. `switch_account` on the account already active returns `{}` without running anything, as the picker just closes. Otherwise the desktop checks that the agent's Gentle Shell lists the extension's command before sending it (a missing command is never sent as a chat message), then sends `/osdy-profile <name>` and answers `{}` once it is written, without waiting for the command to end: the extension asks to confirm in its own dialog, which reaches the phone as an ordinary `dialog_opened`. How the command ends (confirmed, cancelled or failed) is not part of the response. `account_usage` with a `name` runs `/osdy-usage <name>`; without one it refreshes every account (`/osdy-usage --all`), returning `{}` without starting another while such a refresh runs. The usage text arrives as `Account.usage` in a later `patch`. Without the accounts feed, or when the extension's command is missing, the response is `not_ready` with `The Osdy Gentle extension is not available`; a backend that is not running, can't be written to, or (for `account_usage`) doesn't run the command returns `not_ready` too.

```json
{"id":"a1","method":"switch_account","params":{"agentId":"a3","name":"Personal"}}
{"id":"a1","result":{}}
{"id":"a2","method":"account_usage","params":{"agentId":"a3","name":"Personal"}}
{"id":"a2","result":{}}
{"id":"a3","method":"switch_account","params":{"agentId":"a3","name":"Nobody"}}
{"id":"a3","error":{"code":"bad_request","message":"Unknown account \"Nobody\""}}
```

`set_review_mode` and `confirm_review_mode` change the review mode (receipt-driven development) as the desktop's review chip does, and need authentication but not a subscription. A change takes two steps: `set_review_mode` returns `confirm` with Gentle Shell's confirmation `text` (its title, then a blank line and its message when it has one; at most 16 KiB, keeping the start) and an opaque `token`, and nothing is written yet; the desktop shows the same confirmation. The phone shows `text` and sends `confirm_review_mode` with the `token` only when the user approves; declining sends nothing. `token` is a non-empty string of at most 512 UTF-8 bytes and is valid only for the latest confirmation: once the desktop user answers it, a newer `set_review_mode` replaces it, or the switch moved meanwhile (Gentle Shell then asks again and nothing is written), the response is `bad_request` and the phone starts over with `set_review_mode`. A machine-wide off wins over a repository's on, which Gentle Shell's confirmation says. Without `review` (the agent's Gentle Shell doesn't offer the switch or has no `gentle-ai`), while another change is running, or when Gentle Shell fails or doesn't answer, the response is `not_ready`.

```json
{"id":"v1","method":"set_review_mode","params":{"agentId":"a3","enabled":false,"scope":"repository"}}
{"id":"v1","result":{"confirm":{"text":"Turn review mode off for this repository?\n\nReviews stop here; other repositories keep theirs.","token":"r1"}}}
{"id":"v2","method":"confirm_review_mode","params":{"agentId":"a3","token":"r1"}}
{"id":"v2","result":{"state":"disabled"}}
{"id":"v3","method":"confirm_review_mode","params":{"agentId":"a3","token":"r1"}}
{"id":"v3","error":{"code":"bad_request","message":"Unknown or stale confirmation token; ask again with set_review_mode"}}
```

### Usage

`usage_stats` needs authentication but not a subscription. It answers with the two tabs of the desktop's Usage & stats screen, read the way that screen reads them:

- **Subscription** comes through the Gentle Shell of the desktop's active agent tab when it offers subscription usage (that agent is built and started first, as opening the screen does). Otherwise the desktop asks each provider it is signed in to directly, as the screen does. While the Shell is still reading, the desktop waits up to 10 seconds; if nothing arrived by then, `loading` is `true` and the phone asks again. `refresh: true` asks the Shell for fresh usage, as the screen's Refresh button does: within the same 10 seconds the desktop waits until the Shell can take the refresh (its capabilities known and its channel free), then for its answer. A refresh the Shell couldn't take by then is not dropped silently: `loading` is `true` and the phone asks again. A Shell that doesn't refresh on request just answers what it has. The direct path always asks the providers afresh.
- **Stats** come from Gentle Shell's own aggregation when the active agent tab's Shell offers it, otherwise from the desktop's scan of the session files. A Shell that refuses, or doesn't answer within 10 seconds, falls back to the scan. `range` picks what the totals and tables count. `daily` is the screen's chart: the last 30 local days whatever the range for the scan, or the range's days (at most 30) for the Shell's answer.

`params`, when present, must be an object; unknown fields are ignored. `range` must be one of the three strings and `refresh` a boolean; anything else, including positional `params` such as `["7d", true]`, returns `bad_request`. Numbers are the screen's own; a number the source doesn't report is omitted, never estimated. The one exception is `fetchedAt`: when the Gentle Shell doesn't say when it read a ready card, the desktop uses the time it turns the Shell's snapshot into cards for this response, so two reads of the same card can report different times.

The desktop reads usage without holding up the connection: responses to later requests, events and keepalive pongs can arrive before the `usage_stats` response, which keeps its request's `id`.

**Privacy.** Provider tokens, API keys, account ids and emails never leave the desktop: the result carries only what the screen displays. Texts are the desktop's own messages, in its language: an error that Gentle Shell, a provider or the network reports in its own words stays on the desktop, and the phone gets `Could not read subscription usage` as `Subscription.error` or `Usage could not be read for this provider.` as a card's `message` instead. Projects are named as the screen lists them: the folder path for the scan, Gentle Shell's project name otherwise (the same folders `Workspace.root` and `Agent.cwd` already show).

**Limits.** Display text keeps its first 512 UTF-8 bytes. At most 16 providers, 16 limits per provider and 16 windows per limit; at most 50 rows each in `models`, `providers` and `projects`, in the screen's order (largest first); at most 16 notes and 16 `others`. `truncated` appears where a list or a text was cut. A result that still cannot fit the frame limit returns `not_ready`.

```json
{"id":"u1","method":"usage_stats","params":{"range":"7d"}}
{"id":"u1","result":{"subscription":{"providers":[{"id":"openai-codex","title":"ChatGPT · Codex","status":"ok","plan":"plus","fetchedAt":1730000000000,"limits":[{"name":"codex","windows":[{"label":"5h","percent":42,"resetsAt":1730003600000},{"label":"week","percent":9}]}]}]},"stats":{"range":"7d","totals":{"tokens":2665,"cost":1.76,"sessions":3,"messages":4,"activeDays":2,"input":1310,"output":155,"cacheRead":1000,"cacheWrite":200},"daily":[{"date":"2026-10-03","tokens":0,"cost":0.0},{"date":"2026-10-04","tokens":0,"cost":0.0},{"date":"2026-10-05","tokens":0,"cost":0.0},{"date":"2026-10-06","tokens":0,"cost":0.0},{"date":"2026-10-07","tokens":0,"cost":0.0},{"date":"2026-10-08","tokens":300,"cost":0.25},{"date":"2026-10-09","tokens":2365,"cost":1.51}],"models":[{"name":"gpt-5.5","messages":4,"tokens":2665,"cost":1.76,"share":1.0}],"providers":[{"name":"openai-codex","messages":4,"tokens":2665,"cost":1.76,"share":1.0}],"projects":[{"name":"project","sessions":3,"messages":4,"tokens":2665,"cost":1.76}]}}}
{"id":"u2","method":"usage_stats","params":{"range":"90d"}}
{"id":"u2","error":{"code":"bad_request","message":"range must be \"all\", \"30d\" or \"7d\""}}
```

`new_session` works like `resume_session` without a saved conversation: the tab opens in the workspace's folder, and its agent starts a new conversation, as the desktop's New Tab (`Cmd/Ctrl+T`) does in that workspace. `params` must be an object with a string `workspaceId` (unknown fields are ignored); anything else, including positional `params` such as `["w1"]`, returns `bad_request`. An unknown `workspaceId` returns `not_found`.

```json
{"id":"n1","method":"new_session","params":{"workspaceId":"w1"}}
{"id":"n1","result":{"tabId":"t9","agentIds":["a12"]}}
```

`close_session` closes one session, the desktop tab with that `Tab.id`, whatever its workspace, and needs authentication but not a subscription. It names the tab, not an agent, because the phone's workspace list shows tabs: a restored tab that hasn't started has no agents, and a split tab has several, which all close with it. `params` must be an object with a string `tabId` (unknown fields are ignored); anything else, including positional `params` such as `["t9"]`, returns `bad_request`. An unknown `tabId`, including one already closed, returns `not_found`.

The tab closes through the desktop's own close: its agents stop, it goes on the desktop's closed-tab stack (Reopen Closed Tab brings it back) and the desktop shows its usual "closed" notice. The phone asks its user before sending it, more so when the tab's agent is working, so the desktop does not ask again: an agent that is running or waiting for an answer closes at once, as after confirming the desktop's "Close anyway?". Edits the phone can't see are kept instead: a tab holding a file with unsaved edits, or a browser page with unsaved manual-test edits, stays open and the response is `not_ready` (`This tab has unsaved changes on the desktop; close it there`). Closing a workspace's last tab leaves the workspace open with no tabs, without the desktop's "Close the workspace too?" question, so no dialog is left waiting on the desktop. The selected workspace is unchanged; when the closed tab was the one shown, the desktop shows the next one, as its own close does. The tab then disappears from the inventory in the next `agents_changed`, and requests that name its agents return `not_found`.

```json
{"id":"x1","method":"close_session","params":{"tabId":"t9"}}
{"id":"x1","result":{}}
{"id":"x2","method":"close_session","params":{"tabId":"t9"}}
{"id":"x2","error":{"code":"not_found","message":"No tab t9"}}
{"id":"x3","method":"close_session","params":{"tabId":"t4"}}
{"id":"x3","error":{"code":"not_ready","message":"This tab has unsaved changes on the desktop; close it there"}}
```

The phone asks for biometrics before sending `set_permission_mode` with `yolo` or `super-yolo`. The desktop requests the live mode change and saves it as the default when supported, like its permission picker. Unlike the picker, a phone request never falls back to changing the default and restarting the agent.

### Workspace groups

The four group requests require authentication but not a subscription. Params must be objects. Names are trimmed, must not be empty, and duplicates in the same window are made unique just as on the desktop (for example, `Work`, `Work 2`). `badge`, when present, must be an object: `{icon?: string | null, color?: string | null}`. `icon` accepts the desktop's `BadgeIcon` snake_case names. `color` accepts a theme key (`accent`, `info`, `teal`, `success`, `champagne`, `warning`, `danger`, `purple`), not the rendered hex color. An unknown key value is `bad_request`. An absent attribute leaves it unchanged; a `null` attribute clears it. On create, absent or cleared attributes start unset.

A workspace can join only a group in its own window. A cross-window move returns `bad_request` with `A workspace can only join a group in its own window`; an unknown workspace or group is `not_found`. Moving or deleting a group never moves folders or closes workspaces, tabs or agents. Changes go through the normal desktop save and appear in the next `agents_changed` when the inventory changes. If the desktop cannot apply a change because its workspace window is not ready, the response is `not_ready`.

`groups` is always present on a supporting desktop, even when `[]`. It includes empty groups, in the desktop's group order within each window, with windows in the same order as the workspace inventory. A group's `id` is opaque. New groups each get a random 128-bit ID persisted with the group in `workspaces.json`, independent of the owner window's runtime handle or the local numeric group ID. Groups saved before remote support are in the original primary layout and use that layout's reserved namespace plus their saved numeric ID. IDs stay the same across restore, rename, badge and membership changes.

`collapsed` is the desktop's state, sent as the phone's initial default. The phone can collapse or expand independently and stores that choice locally per desktop and group ID. Group requests never write desktop collapse state.

### Model profiles

`get_profiles` and `profile_action` give the phone the desktop's Profiles screen (`/gentle:profiles`): named model profiles that set the model, effort and service tier each agent uses. They need authentication but not a subscription. Both name an agent because profiles belong to its tab: the folder decides the repository pin, the tab's Gentle Shell owns the stores, and "this session" is that agent's session. The desktop runs each request through the screen itself, without showing it: the same stores, the same Gentle Shell requests (`get_config`, `set_config`, `apply_profile`, `clear_profile_binding`) or the same files when the Shell doesn't serve them, and the same rules. Messages are the screen's own, in the desktop's language.

`profile_action` takes an object with `agentId`, `op` and the operation's params; unknown fields are ignored. Every op except `create`, `import`, `unlink` and `confirm` names a saved `profile`; an unknown one returns `not_found`. Each op starts from the saved profile (the phone keeps its own unsaved edits and sends them with `save`), so an op that saves first on the desktop finds nothing to save here.

| `op` | Params | What the screen does |
| --- | --- | --- |
| `create` | `name` | New: an empty profile. |
| `duplicate` | `profile`, `name?` (omitted or empty: `<profile>-copy`) | Duplicate. |
| `rename` | `profile`, `name` | Rename; the clone pin and the profile fallbacks follow it, a committed declaration is only reported. |
| `delete` | `profile` | Delete, refused for the global default and for a profile the repository's clone pin or declaration names (remove the pin with `use_in_repository` or `publish` first). The phone asks its user before sending it. |
| `save` | `profile`, `edits: [Edit]` (at most 512, applied in order) | The table's edits, then Save. |
| `use_in_session` | `profile` | Use in this session. |
| `make_default` | `profile` | Make default. The desktop's own path always asks first (`confirm`); through Gentle Shell's `apply_profile`, the Shell may apply it at once or ask with its own dialog. |
| `use_in_repository` | `profile` | Use in this repo: pins the profile for this clone, or removes the clone pin when it already names it. |
| `publish` | `profile` | Publish to repo: writes the committed declaration, or removes it when it already names the profile. |
| `unlink` | — | Clear session binding. |
| `export` | `profile` | Export: the result's `export` is the file Gentle Shell's `/gentle:profiles export` writes (`fileName: "profiles.export.json"`, `text`); the phone saves or shares it. Nothing is written on the desktop. |
| `import` | `text` (an export's contents) | Import: adds the profile, or asks first (`confirm`) when one of that name exists. |
| `confirm` | `token` | Accepts the latest `confirm` (see below). |

**Edit**, one change the table makes, as an object with `kind`:

| `kind` | Fields | Checked as the table offers it |
| --- | --- | --- |
| `model` | `row`, `model: string \| null` | `model` is a `Profiles.models[].id` or a custom `provider/model` id the screen accepts; `null` inherits (the orchestrator: leaves it untouched). A new model clears the row's tier. |
| `thinking` | `row`, `level: string \| null` | `level` is one of `thinkingLevels` the row's effort menu lists: only `off` for a model whose `reasoning` is `false`, every level otherwise (the `all` row: only levels every agent's model supports). The orchestrator has an effort only once it routes a model. `null` inherits. |
| `tier` | `row` (not `all`), `tier: "fast" \| "standard"` | Only for a routed model whose `fast` is `true`. |
| `allFast` | — | "All Fast": every compatible route in Fast. |
| `mode` | `mode: "organic" \| "full-delegation"` | Orquestador: Orgánico or Delegación total. |
| `controlledEngineering` | `enabled: bool` | Controlled Engineering on or off. |

`row` is `orchestrator`, one of `Profiles.agents`, or `all` (the screen's "every agent" row, which sets every agent row). A malformed edit (an unknown `kind`, a level outside `thinkingLevels`, a tier or mode the table lacks) returns `bad_request` before anything runs; a row, model or level the screen doesn't offer returns `bad_request` with nothing saved.

**Answers.** The result carries the screen's `state` after the operation and its status line as `message` when it shows one. When the screen refuses or fails the operation (an invalid or taken name, a protected delete, a write Gentle Shell refused), the response is `bad_request` with the screen's message; nothing is saved unless the message says so. While the desktop's Profiles screen is open for the same tab, or another request for that agent is still running, `profile_action` returns `not_ready` (`get_profiles` then reads the open screen). A screen that can't load (Gentle Shell hasn't said whether it serves its config, or a store is invalid), or an operation that hasn't settled within 30 seconds, returns `not_ready` with the reason; after a timeout the phone reads `get_profiles` again, since the operation may still finish.

**Confirmations.** Where the desktop shows a confirmation (Make default's plan, Gentle Shell's own `apply_profile` dialog, replacing a profile on import), nothing is done yet: the result has `confirm` with the dialog's `text` (its title, a blank line, then its lines; at most 16 KiB) and an opaque `token`. The phone shows `text` and sends `op: "confirm"` with the `token` only when the user approves; declining sends nothing. Only the latest confirmation the desktop asked (for any agent) is valid, for that agent, and once: another one replaces it, and a used, replaced or unknown token returns `bad_request`. Confirming may ask again (Gentle Shell can answer an apply with its own dialog).

**Privacy.** Profiles carry model ids, efforts and tiers, never credentials: no `auth.json`, provider tokens or account details reach the phone. Notices may name files on the desktop (`profiles.json`, a pin's path), as the screen does.

```json
{"id":"p1","method":"get_profiles","params":{"agentId":"a3"}}
{"id":"p1","result":{"profiles":[{"name":"balanced","roles":2,"default":true,"session":false,"pinned":false,"declared":false,"mode":"organic","controlledEngineering":false,"routes":[{"row":"orchestrator","model":"openai/gpt-6-sol","thinking":"high","tier":"fast"},{"row":"gentle-ai-worker","model":"anthropic/haiku","thinking":"off"},{"row":"gentle-ai-explore","thinking":"low"}],"notes":[]},{"name":"cheap","roles":0,"default":false,"session":true,"pinned":true,"declared":false,"mode":"full-delegation","controlledEngineering":true,"routes":[],"notes":[]}],"agents":["review-refuter","review-validator","gentle-ai-explore","gentle-ai-worker"],"models":[{"id":"openai/gpt-6-sol","name":"GPT-6 Sol","reasoning":true,"fast":true},{"id":"anthropic/haiku","name":"Haiku","reasoning":false,"fast":false}],"thinkingLevels":["off","minimal","low","medium","high","xhigh","max"],"default":"balanced","session":"cheap","pin":{"local":"cheap","declaration":null,"winner":"cheap"},"shown":"cheap","piDefault":{"model":"openai/gpt-6-sol","thinking":"high"},"notices":["This repository pins \"cheap\" (local pin at /Users/osdy/project/.git/gentle-ai/profile-pin.json), so its subagent launches resolve that profile instead of the global routing."]}}
{"id":"p2","method":"profile_action","params":{"agentId":"a3","op":"save","profile":"balanced","edits":[{"kind":"model","row":"all","model":"anthropic/haiku"},{"kind":"thinking","row":"orchestrator","level":"xhigh"},{"kind":"mode","mode":"full-delegation"}]}}
{"id":"p2","result":{"state":{"profiles":[…],"…":"…"},"message":"Saved \"balanced\"."}}
{"id":"p3","method":"profile_action","params":{"agentId":"a3","op":"delete","profile":"balanced"}}
{"id":"p3","error":{"code":"bad_request","message":"Profile balanced is active. Apply another profile before deleting it."}}
{"id":"p4","method":"profile_action","params":{"agentId":"a3","op":"make_default","profile":"cheap"}}
{"id":"p4","result":{"state":{"…":"…"},"confirm":{"text":"Make \"cheap\" the default?\n\n…","token":"p7"}}}
{"id":"p5","method":"profile_action","params":{"agentId":"a3","op":"confirm","token":"p7"}}
{"id":"p5","result":{"state":{"…":"…"},"message":"…"}}
{"id":"p6","method":"profile_action","params":{"agentId":"a3","op":"export","profile":"cheap"}}
{"id":"p6","result":{"state":{"…":"…"},"export":{"fileName":"profiles.export.json","text":"{\n  \"kind\": \"gentle-pi.agent_model_profile\",\n  \"version\": 1,\n  \"name\": \"cheap\",\n  \"config\": {}\n}\n"}}}
```

### Engram

`engram_memories`, `engram_memory`, `engram_sync` and `engram_unignore` give the phone the desktop's Memory screen for an agent's folder. They need authentication but not a subscription, and the desktop answers them when ready, without holding up the connection's other traffic. The desktop reads Engram over its local HTTP API exactly as the screen does (the same address, token and queries); Engram itself is never exposed to the phone, and no Engram URL or token is sent.

**List and search.** `engram_memories` takes an object with `agentId`, `scope` and the optional `query` and `limit`; unknown fields are ignored. `scope: "project"` is the screen's This project: the Engram project Engram assigns to the agent's `cwd`, returned as `project`. `scope: "all"` is All projects; `project` is still the agent's. `query` is trimmed. An empty or omitted `query` browses the newest `limit` memories (default 60, the screen's page) and sets `more` when Engram holds more; the phone loads more by asking again with a larger `limit`. A non-empty `query` is Engram's search: its best matches, at most 40, never with `more`. A folder Engram doesn't know (no project yet) returns `project: null` and, for `scope: "project"`, `items: []`, as the screen shows no memories there. A missing or bad `scope`, a `query` over 512 bytes, a `limit` outside 1–1000 or of the wrong type, or positional `params` return `bad_request`.

**Detail.** `engram_memory` returns one memory with its `content`, as the screen's detail shows it; `id` must be a positive integer. A memory Engram doesn't return returns `not_found`.

**Sync.** `engram_sync` runs `engram sync` in the agent's `cwd`, as the screen's Sync button does, without asking first. `engram_unignore` does the screen's Stop ignoring: it adds `!.engram/` to the folder's `.gitignore`. Both answer `SyncDone` with the strip the screen shows: `ok` and its `message`. After a sync, `ignored` is the screen's warning that git ignores `.engram/`; the phone shows it with a **Stop ignoring** button that sends `engram_unignore`. After `engram_unignore`, `ignored` names the rule that still ignores `.engram/` (the `message` says to change it by hand). A sync or unignore that fails is still a result, with `ok: false` and the screen's error as `message`.

**Errors.** An unknown agent returns `not_found` (`No agent <id>`). When Engram can't be reached or fails a list, `engram_memories` returns `not_ready` with the screen's message (such as `Engram is not running. Gentle Shell starts it with the first session.`). Messages are the screen's own, in the desktop's language. Any of the four returns `not_ready` when the desktop doesn't answer in time or the result cannot fit the frame limit.

```json
{"id":"e1","method":"engram_memories","params":{"agentId":"a3","scope":"project"}}
{"id":"e1","result":{"project":"osdy-code-desktop","items":[{"id":42,"type":"decision","title":"Use the Memory screen's client","project":"osdy-code-desktop","scope":"project","topicKey":"remote/engram","revisionCount":2,"createdAt":"2026-01-01 10:00:00","updatedAt":"2026-01-02 10:00:00"}],"more":true}}
{"id":"e2","method":"engram_memory","params":{"agentId":"a3","id":42}}
{"id":"e2","result":{"id":42,"type":"decision","title":"Use the Memory screen's client","project":"osdy-code-desktop","scope":"project","topicKey":"remote/engram","revisionCount":2,"createdAt":"2026-01-01 10:00:00","updatedAt":"2026-01-02 10:00:00","content":"**What**: …\n**Why**: …"}}
{"id":"e3","method":"engram_sync","params":{"agentId":"a3"}}
{"id":"e3","result":{"ok":true,"message":"…","ignored":"git ignores .engram/ (.gitignore:3 (.engram/)), so this sync won't be shared through the repository."}}
{"id":"e4","method":"engram_unignore","params":{"agentId":"a3"}}
{"id":"e4","result":{"ok":true,"message":"Added !.engram/ to .gitignore: commit .engram/ to share these memories."}}
{"id":"e5","method":"engram_memories","params":{"agentId":"a3","scope":"all","limit":0}}
{"id":"e5","error":{"code":"bad_request","message":"limit must be between 1 and 1000"}}
```

### Previews

`list_previews` and `open_preview` let the phone open desktop web apps (`npm run dev` and the like) in its system browser. Both need authentication but not a subscription, and take an object; unknown fields are ignored, and positional `params`, a missing or empty `agentId` or `previewId`, or one over 512 bytes return `bad_request`.

**Which servers.** A preview is a loopback `http` URL (`localhost`, `127.0.0.1` or `[::1]`) printed by the agent's tool output or by a terminal pane in the same workspace, including in another tab. A Gentle Design canvas URL reported by the agent's tool result or canvas notification also counts. Terminal colors don't change the URL, and a URL need not be followed by a delimiter or newline. If later output extends that same token, the updated URL replaces it. `https` and other hosts are never listed. One preview per origin (scheme, host and port) across both sources: a later URL of the same origin replaces the earlier one and moves it first. The newest 16 are kept, newest first. `id` is opaque and stays the same for an origin while the desktop runs; `url` is the URL as printed. An agent with no previews returns `previews: []`; an unknown agent returns `not_found` (`No agent <id>`). The list is not a liveness check: a server may have stopped since.

**Not on the internet route.** `list_previews` answers as usual, but the phone couldn't reach the desktop's address: `open_preview` returns `unsupported` (`Previews are not available over Relay`) before any proxy starts.

**Opening.** `open_preview` starts, or reuses, a proxy for that preview's origin on the address the bridge listens on (Tailscale or local network), at a port the system picks, and returns `url`: `http://<desktop-ipv4>:<port>/__osdy_preview?token=<base64url, 32 bytes>&next=<path>`, where `next` is the preview's path and query, percent-encoded (`/` when it has none). The phone opens it in the system browser as is. The token works once and only for 2 minutes; every `open_preview` mints a new one. A preview the agent doesn't have returns `not_found` (`No preview <id>`); a dev server that doesn't accept connections returns `not_ready` (`The dev server is not running`).

**Proxy.** The token's page sets an `HttpOnly`, `SameSite=Lax` cookie `osdy_preview_<port>` for that proxy and redirects (`302`, with `Cache-Control: no-store` and `Referrer-Policy: no-referrer`) to `next`; an expired, used or wrong token returns `403`, a `next` that isn't a path on the proxy (not starting with a single `/`) returns `400`. Entry errors also send both privacy headers. From then on the browser uses the dev server through the proxy: every request and WebSocket upgrade (hot reload) must carry the cookie, or it gets `403`. The proxy forwards to the loopback origin only, rewriting `Host`, and `Origin` and `Referer` from the proxy's origin to the dev server's, so the project runs as is (no `--host`, no allowed-hosts setting); it removes every `osdy_preview_` cookie and any `Referer` pointing at `/__osdy_preview` (including on a different preview port) before forwarding, and a `Location` pointing at the dev server comes back pointing at the proxy. A WebSocket upgrade whose `Origin` is present and isn't exactly the proxy's (`http://<desktop-ipv4>:<port>`) returns `403`.

**Framing.** Each HTTP request uses its own connection (`Connection: close`) and carries exactly one request: the proxy forwards the head and the body its framing gives (`Content-Length` bytes, or `chunked` chunks up to the last one and its trailers), and never anything the browser sends after it. Before the dev server is dialed, the proxy returns `400` for a request head over 64 KiB, malformed (a folded line, a control byte in a header, not UTF-8), not in origin form (`/path`), on a version other than `HTTP/1.0` or `HTTP/1.1`, with more than one or a bad `Content-Length`, with a `Transfer-Encoding` other than exactly `chunked` (or on `HTTP/1.0`), with both headers, or for an upgrade with a body; a bad chunk later also ends the connection. An upgrade is a WebSocket only once the dev server answers `101 Switching Protocols`: then bytes go both ways until either side closes; any other answer is relayed and the connection closed. A dev server that stopped returns `502`.

**Limits.** All proxies serve at most 64 connections at once, and at most 16 from one address; a connection past either limit is closed at once, before it is read. A dev server may take 120 seconds to start a response and then pause up to 120 seconds; a WebSocket that carries nothing either way for 10 minutes is closed.

**Lifetime.** The proxies stop when remote access is turned off, its route or address changes, the desktop quits, or any paired device is revoked (their links, cookies and open connections, WebSockets included, stop working). Closing a terminal pane removes its contribution to the workspace's previews. A proxy stops once its origin is in no agent's previews, regardless of which source printed it. An `open_preview` invalidated while in progress returns `not_ready` (`The preview is no longer available`) if its bridge connection is still open. A fresh `open_preview` starts a proxy again (the old cookie no longer works, a new port may be picked).

**Shared host.** Every proxy is a port on the same desktop address, and browsers send a host's cookies to all its ports: the cookie is named per port and the proxy strips every `osdy_preview_` cookie before forwarding, but another HTTP service listening on that address would receive the cookies of the phone's browser. Previews assume that address serves nothing else to that browser; a dedicated HTTPS host name per preview is not provided.

```json
{"id":"v1","method":"list_previews","params":{"agentId":"a3"}}
{"id":"v1","result":{"previews":[{"id":"p1f0c9a27d3b4e611","url":"http://localhost:5173/"}]}}
{"id":"v2","method":"open_preview","params":{"agentId":"a3","previewId":"p1f0c9a27d3b4e611"}}
{"id":"v2","result":{"url":"http://100.101.102.103:53817/__osdy_preview?token=Zk9…Q&next=%2F"}}
{"id":"v3","method":"open_preview","params":{"agentId":"a3","previewId":"p1f0c9a27d3b4e611"}}
{"id":"v3","error":{"code":"not_ready","message":"The dev server is not running"}}
```

### Generative UI

The agent shows interactive surfaces in the conversation with the `gentle_ui` tool (from the `gentle-ui` extension the desktop ships): `diagram`, `table`, `form`, `checklist`, `kanban`, `chart`, `sequence`, `erd`, `state`, `timeline`, `html` and `review`. The desktop keeps no copy of its own: every version of a surface is a `gentle_ui` tool result's or a `gentle-ui.event` message's details, and the desktop rebuilds the surfaces from the conversation. The phone gets the same thing: it never rebuilds a surface from `args` (cut at 16 KiB, and an `update` holds only a patch). `genui_surfaces` and `genui_event` need authentication but not a subscription, and take an object; unknown fields are ignored, and positional `params` return `bad_request`.

**Which item is a surface.** A `tool` item whose `name` is `gentle_ui` carries `ui: {id, action, version?}`: the surface it shows (`action: "show"`), changes (`"update"`) or closes (`"close"`), and the version its result holds once it has one. While a `show` call runs, its surface's id isn't known yet (the extension may pick another id than the one asked for), so `ui` appears once the result arrives; `update` and `close` name it from the start. `ui` is omitted while the id or the action is unknown (a `show` without a result, an unknown `action`, an `id` that isn't a surface id); a failed `update` or `close` keeps its `ui`, without `version`. A `message` item whose `type` is `gentle-ui.event` (the user's edits, a docs request, or a template the user inserted) carries `ui: {id, version, inserted?: true}`: the surface and the version it records (for a docs request, the version it was about); `inserted: true` marks a template the user inserted, a new surface that lives at that message. The desktop draws each surface's live card at its latest `gentle_ui` item (or at its `inserted` message when it has no `gentle_ui` item after it) and a quiet line at the earlier ones; the phone can do the same with these fields.

**Snapshots.** `genui_surfaces` returns the agent's surfaces in the order they first appeared in its conversation, each at its latest version (see **Surface**). A surface the agent closed stays in the list with `closed: true` and `spec: null`. With `id`, the list holds only that surface; an `id` the conversation doesn't have returns `not_found` (`No surface <id>`). The desktop adds `export` for the kinds it exports: `svg` (the desktop's own drawing, light colors) for `diagram` and `chart`, and `mermaid` for `diagram`, `sequence`, `erd`, `state` and `timeline`, so the phone needn't lay them out itself; an export is left out when the spec doesn't parse. The phone asks again when a `ui` item with a newer `version` arrives in a `patch`.

**Limits.** A result that doesn't fit the 1 MiB frame first loses every `export`; if it still doesn't fit, the largest specs are dropped one by one (`spec: null` with `truncated: true` on that surface) until it does. The phone then asks for a truncated surface alone with `id`: an `html` spec, the largest kind, holds at most 512 KiB of page and fits a frame on its own. A surface that can't fit even alone comes back truncated; the phone shows it as unavailable. A list that can't fit even without specs returns `not_ready`.

**Edits.** `genui_event` sends the user's edits to the agent as the desktop's surfaces send them: the desktop builds the same `/gentle-ui:event {id, version, changes, summary, spec, note?}` extension command and runs it the same way, never as a chat prompt (no user turn is added; the extension records the edits in the conversation as a `gentle-ui.event` message for the agent). `id` matches `^[a-z0-9][a-z0-9_-]{0,63}$`; `version` is a non-negative integer, the surface version the edits were made on; `changes` is an array, the kind's change records as the desktop's surfaces make them (such as a kanban's `{op: "order", column, cards}`, or `{op: "message", text}` and `{op: "context", …}` for `html`); `summary` is the lines the agent reads about the edits, an array of strings (a single string is taken as one line), at most 16 KiB in total; `spec` is the whole edited spec, an object (for `html`, whose spec the user doesn't edit, any object; the extension keeps the agent's); `note` is the user's optional note for the agent, at most 16 KiB. Anything else returns `bad_request`. The desktop then waits up to 15 seconds for the extension's answer:

- `{ok: true, current}`: the extension took the edits; `current` is the surface at its new version (or at the same one, for `html` context and docs requests, which don't change the spec). `current.spec` is the one the conversation records for that version; when that record hasn't reached the desktop yet, it is the `spec` the phone sent (the extension's normalized copy follows in the conversation).
- `{ok: false, error}`: the extension refused them, with its reason (in English): the agent changed the surface meanwhile (`version` is stale; the phone shows the error and the newer version, from `genui_surfaces`, and lets the user send again), the agent no longer has that surface open, or the spec is invalid. Nothing was recorded.

An unknown agent returns `not_found` (`No agent <id>`); an agent whose Gentle Shell isn't ready, a command that can't be written or isn't run, or no answer within the 15 seconds returns `not_ready` (after a timeout, the edits may still arrive: the phone reads `genui_surfaces` again); an agent whose Gentle Shell doesn't list the `gentle-ui:event` command (the extension is missing or turned off) returns `unsupported`, and nothing is sent. Edits can be sent while the agent works, as on the desktop: the extension delivers them to the agent as steering.

```json
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":12,"items":[{"kind":"tool","callId":"c9","name":"gentle_ui","args":"{\n  \"action\": \"show\",\n  \"kind\": \"kanban\", …","status":"done","output":"Kanban \"Sprint\" (sprint, v1): …","ui":{"id":"sprint","action":"show","version":1}}],"running":true}}
{"id":"g1","method":"genui_surfaces","params":{"agentId":"a3"}}
{"id":"g1","result":{"surfaces":[{"id":"arch","version":3,"kind":"diagram","title":"Checkout","spec":{"nodes":[{"id":"api","label":"API"}],"edges":[]},"export":{"svg":"<svg …</svg>","mermaid":"flowchart TB\n  …"}},{"id":"sprint","version":1,"kind":"kanban","title":"Sprint","spec":{"columns":[…]}},{"id":"ui-1","version":2,"kind":"table","spec":null,"closed":true}]}}
{"id":"g2","method":"genui_event","params":{"agentId":"a3","id":"sprint","version":1,"changes":[{"op":"order","column":"doing","cards":["login"]}],"summary":["Moved \"Login\" to In progress"],"spec":{"columns":[…]}}}
{"id":"g2","result":{"ok":true,"current":{"id":"sprint","version":2,"kind":"kanban","title":"Sprint","spec":{"columns":[…]}}}}
{"id":"g3","method":"genui_event","params":{"agentId":"a3","id":"sprint","version":1,"changes":[],"summary":[],"spec":{"columns":[…]}}}
{"id":"g3","result":{"ok":false,"error":"The agent changed this board meanwhile (now v2); review your edits on it and send again."}}
{"id":"g4","method":"genui_event","params":{"agentId":"a3","id":"Sprint!","version":1,"changes":[],"summary":[],"spec":{}}}
{"id":"g4","error":{"code":"bad_request","message":"id must match ^[a-z0-9][a-z0-9_-]{0,63}$"}}
```

### Images

The phone shows the conversation's images as the desktop does: the images you attached to a message, the ones a tool returned (a page screenshot) and the ones an assistant answer embeds in its Markdown (`![alt](src)`). Items never carry image bytes: `user` and `tool` items name their images with `images: [ImageRef]`, and `transcript_image` downloads one in chunks, as `pal_sprite` does. It needs authentication but not a subscription.

**References.** `ImageRef.id` is the SHA-256 of the image's bytes (lowercase hex), so the phone keeps images by it and downloads only one it doesn't have; `mime` is the image type detected from the bytes (`image/png`, `image/jpeg`, `image/gif`, `image/webp`, …; `application/octet-stream` when none is recognized) and `size` the byte count. An item carries at most its first 8 images, in the desktop's order; with more, the item gets `truncated: true`. An image whose data the desktop can't decode is left out. `images` is omitted when there are none.

**Request.** `transcript_image` takes an object with `agentId`, `offset` and exactly one of `image` and `src`; unknown fields are ignored. It returns the image's bytes from `offset`: at most 524288 per response, base64 in `data`, with `offset` echoed, `total` the image's size in bytes and `mime` its type as detected from the bytes. The phone asks again at `offset` plus the bytes received until it has `total`. An `offset` at or past `total`, both or neither of `image` and `src`, an empty `agentId`, `image` or `src`, an `agentId` or `image` over 512 bytes, or positional `params` return `bad_request`. An unknown agent returns `not_found` (`No agent <id>`).

- **`image`** serves only an image a `user` or `tool` item of that agent's current conversation names in its `images`. Any other id (another agent's, a conversation that was replaced, an image past an item's first 8) returns `not_found` (`No image <id> in the conversation`).
- **`src`** serves an assistant Markdown image, given as it appears in the Markdown: a base64 `data:` URI, or a local file as a path (relative to the agent's `cwd`, or absolute) or a `file://` URL. `src` is not percent-decoded, and a query or fragment is part of the path. A file is served only when its path, with symlinks resolved, is inside the agent's `cwd` (also resolved), outside the desktop app's own data folder, and names a regular file. Either way, the bytes must be a PNG, JPEG, GIF or WebP image, detected from the bytes, of at most 10485760 bytes (10 MiB). Anything else (a path outside the folder by `..`, an absolute path or a symlink, a missing file, a folder, a file that isn't one of those images or is larger, an `http(s)` or other URL, which the desktop never fetches) returns `not_found` (`No image at that source in the agent's folder`). A file that changes while the phone downloads it can arrive mixed; the phone starts over when `total` changes.

```json
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":7,"items":[{"kind":"user","text":"What's wrong here?","images":[{"id":"9f86d0…0a08","mime":"image/png","size":700000}]}],"running":true}}
{"id":"i1","method":"transcript_image","params":{"agentId":"a3","image":"9f86d0…0a08","offset":0}}
{"id":"i1","result":{"data":"iVBORw0K…","offset":0,"total":700000,"mime":"image/png"}}
{"id":"i2","method":"transcript_image","params":{"agentId":"a3","image":"9f86d0…0a08","offset":524288}}
{"id":"i2","result":{"data":"…","offset":524288,"total":700000,"mime":"image/png"}}
{"id":"i3","method":"transcript_image","params":{"agentId":"a3","src":"docs/screenshot.png","offset":0}}
{"id":"i3","result":{"data":"/9j/4AAQ…","offset":0,"total":48213,"mime":"image/jpeg"}}
{"id":"i4","method":"transcript_image","params":{"agentId":"a3","src":"../../.ssh/id_ed25519","offset":0}}
{"id":"i4","error":{"code":"not_found","message":"No image at that source in the agent's folder"}}
```

### Files

`read_file` is a read-only preview, not a download or an editor. It needs authentication but not a subscription. It takes an object with `agentId` (a non-empty string of at most 512 UTF-8 bytes) and `path` (a string of at most 4096 UTF-8 bytes). Unknown fields are ignored. It uses `list_dir`'s path syntax and ignore rules: every parent must be a listed folder and the leaf a listed regular file, regardless of whether the listing's first 500 entries included it. The empty path names the `cwd` itself and returns `not_found`, as does any other folder, a missing or dangling entry, a non-regular file, a missing agent or `cwd`, or a path hidden by ignore rules or `.git`. Symlinks may be followed only inside the resolved `cwd`, through allowed entries, including at the resolved target. The desktop checks the file it opens, not just its name before opening: a symlink change must not expose an outside, ignored or `.git` target, nor one in the desktop app's own data folder. Invalid path syntax (including NUL), malformed params and oversized fields return `bad_request`; an eligible file that cannot be read returns `not_ready`.

**Text and binary.** Like the desktop viewer's `read_text` (`features/files/viewer.rs`), a NUL in the first 8192 bytes or invalid UTF-8 means `kind: "binary"`; the response gives `size` in bytes but no content. The bridge applies the test to the preview bytes only. It reads at most 131073 bytes and returns at most the first 131072 bytes (128 KiB) as text, cutting at a UTF-8 boundary. An incomplete character at the cut is dropped, not treated as binary; invalid UTF-8 at EOF is binary. An empty file is text. `size` is the file's byte length as read from the opened file's metadata; `truncated: true` on text means only a prefix was returned. There is no load-anyway option or offset. Even if every text byte needs six bytes of JSON escaping, the whole result fits under 1 MiB.

```json
{"id":"f1","method":"read_file","params":{"agentId":"a3","path":"notes.txt"}}
{"id":"f1","result":{"kind":"text","text":"hello\n","size":6}}
{"id":"f2","method":"read_file","params":{"agentId":"a3","path":"logo.png"}}
{"id":"f2","result":{"kind":"binary","size":3261}}
```

### Git

The phone uses the desktop's Changes, History and Branches views' Git operations. Every `git_*` method needs authentication but not a subscription. The paired device token (`pair` or `hello`) is the desktop-side gate, independent of the agent's permission mode; see [ADR-0007](adr/0007-remote-git-files-pal.md). The desktop resolves `agentId` to its current `cwd` and that folder's Git worktree via `git::toplevel`, using the agent's project backend like the desktop. An unknown agent, a missing worktree or a non-repository returns `not_found`. `git_status` and `git_commit` leave out the files in the desktop app's own data folder, and the `oldPath` of one renamed out of it; `git_diff` answers `not_found` for both. The caller cannot supply a repository root, command, Git options, revision expression, refspec, or pathspec. Git paths are literal, `/`-separated names relative to the repository top level, which can differ from the agent's `cwd`. They cannot address `.git`, escape that worktree or cause a diff to read through a symlink (Git can compare the link itself).

**Params and paging.** Params are objects; unknown fields are ignored, but unknown ops, bad enum values, missing required fields, NULs and invalid names or path syntax return `bad_request` before anything runs. Ids, ref names and other selectors are non-empty and at most 512 UTF-8 bytes, except paths (4096 bytes) and cursors (1024 bytes). Commit selectors are full object ids (40 or 64 lowercase hex digits for the repository's object format) of commits in the repository. The desktop resolves selectors by type (e.g. a local branch name is not a tag or an option) and checks the target still exists before acting; missing targets return `not_found`. Text input for messages is at most 16 KiB per field; remote URLs are at most 2048 UTF-8 bytes. `stage` and `unstage` take 1–32 distinct paths and only current status rows on the requested side (including a conflict for staging). The desktop supplies the old path for a rename from the current status, not from client input.

For paged reads, `limit` is an integer from 1 to 100, default 50. Omit `cursor` for the first page, then pass `nextCursor` back unchanged with the same method, agent and selectors. It is absent on the last page. These are views of the current repository, not snapshots: an edit can move rows between pages. A malformed, wrong-view or out-of-range cursor returns `bad_request` and the phone starts over without it. Single-tip history and `git_commit` also reject a cursor if the resolved tip or commit changed; all-refs history can move between pages. Pages may hold fewer rows than requested to fit the serialized 1 MiB frame (including the envelope and JSON escaping); continue at the next unread row. Display text keeps at most 512 UTF-8 bytes per field, except patch and commit message text (128 KiB), and action/error messages (16 KiB). `GitCommit` bounds each nested list to 32 elements. Cut text at a UTF-8 boundary, never shorten a selector; omit entries whose selectors cannot be represented. `truncated: true` means a field or entry was cut or omitted, not simply that more pages are available. If even the required fields cannot fit, return `not_ready`. Reads and actions answer when ready without holding up other connection traffic.

**Reads.** Source names below are under `crates/app/src/features/`.

| Method | What the phone gets | Desktop source |
| --- | --- | --- |
| `git_status` | The Changes view's split index/worktree status in desktop order, with conflicts, HEAD/upstream counts, the operation in progress (if any) and LFS availability. A file edited on both sides holds both statuses; a clean repository has `entries: []`. The branch can exist before the first commit (`head.oid: null`). | `git/changes.rs::work_tree`, `git/log.rs::in_progress`, `git/ops.rs::lfs_available` |
| `git_diff` | One path's unified patch. `head` compares the worktree against HEAD (both sides), with the viewer's staged-then-unstaged fallback on unborn HEAD; `staged` compares the index against HEAD (empty tree before the first commit); `unstaged` compares the worktree against the index. A new untracked file is shown as an addition in `head` or `unstaged`. `commit` compares the selected commit against its first parent (empty tree for a root commit); a missing file in the selected view returns `not_found`, but a known unchanged file returns an empty text patch. Use the current or commit row's `path` for renamed/deleted files, including when no worktree file exists. Binary differences give no patch or raw bytes. Text is plain, with no color, external diff or text conversions, and keeps the first 128 KiB (at a line break if possible, otherwise a UTF-8 boundary). | `files/viewer.rs::load_patch`, `load_commit_patch`, `untracked_patch`; use the separate comparisons from `git/changes.rs::work_tree` and `staged_diff` |
| `git_log` | History in the desktop's topological order, newest first; `total` counts commits in that walk before paging. Default `scope` is `head`; `branch` selects one local branch, falling back to `head` if it is gone or now current, as the desktop does. The result identifies the scope actually read. Default `mode` is `full`; `first_parent` follows just first parents (`all` always uses `full`). An unborn HEAD has `total: 0` and `commits: []`. | `git/log.rs::history_mode`, `earlier` for a single tip; `history/mod.rs::load_earlier` re-reads the all-refs walk |
| `git_commit` | Full commit message (bounded as above) and the paged file list against the first parent, or against the empty tree for a root commit. Omit `commit` to read HEAD, for example to prefill Amend. No commit at HEAD returns `not_found`. Read each file's patch with `git_diff` and the returned `hash`. | `git/ops.rs::message`, `commit_files`; `git/changes.rs::last_commit_message` for desktop Amend's summary/body split |
| `git_refs` | One list in the desktop's order: local branches, remote-tracking branches, tags, configured remote names, stashes, worktrees, or submodules. `worktree_prune` is the desktop's dry-run list of worktree metadata Git would prune. It takes no `cursor` or `limit` and must fit in full (at most 64 KiB for the serialized entries array), or returns `not_ready`; never approve a truncated list. | `git/refs.rs::refs_snapshot`, `preview_prune_worktrees`; `git/log.rs::history_mode` for remote names |

**Actions.** `git_action` takes one `op`, with its own fields at the top level like `profile_action`. **Biometrics** marks destructive ops: the phone shows the target and effect and requires a successful biometric prompt before sending that request. Cancelling sends nothing. This includes losing local work or saved refs, rewriting history, publishing to a remote, and changing a configured remote destination. No biometric proof or bypass flag is sent; the desktop still requires the paired token. The phone also keeps the desktop's ordinary warnings (for example, switching with uncommitted edits); they are not a replacement for biometrics.

| `op` | Fields | Desktop function and effect | Biometrics |
| --- | --- | --- | --- |
| `stage` | `paths: [string]` | `git/changes.rs::stage`: stage selected unstaged or untracked entries, including removals. | No |
| `stage_tracked` | — | `git/changes.rs::stage_tracked`: stage all tracked edits, leaving untracked files out. Stage All in the Untracked group uses `stage` with its rows. | No |
| `unstage` | `paths: [string]` | `git/changes.rs::unstage`: unstage selected index entries. | No |
| `unstage_all` | — | `git/changes.rs::unstage_all`: unstage all, also before the first commit. | No |
| `discard` | `path`, `side: "staged" \| "unstaged"` | `git/changes.rs::discard`: staged resets both sides to HEAD (removes a staged new file); unstaged restores from the index (deletes an untracked file). | Yes |
| `commit`, `commit_push` | `summary`, `description?` (default `""`), `amend?: bool` (default `false`) | `git/changes.rs::commit`; `files/changes.rs::ChangesView::commit` calls `git/changes.rs::push` only after a successful commit for `commit_push`. Empty summary is allowed only for amend, which then keeps the old message. | `commit` only with `amend: true`; `commit_push` always |
| `generate_commit_message` | — | `files/changes.rs::generate_message`: return `{summary, description, truncated?: true}` from the same staged-diff one-shot prompt; no commit. | No |
| `stash_push` | `message?` (default `""`) | `git/changes.rs::stash_push`: moves staged, unstaged and untracked changes to a new stash, leaving the working tree clean. | Yes |
| `stash_apply`, `stash_pop`, `stash_drop` | `name`, `hash` (from the same stash row) | `git/refs.rs::stash` with `Apply`, `Pop` or `Drop`. Recheck the stash's hash at that `stash@{n}` so renumbering cannot redirect an action to another stash. Pop drops the stash only on success. | Pop and drop |
| `fetch` | — | `git/ops.rs::fetch_all`: fetch every configured remote and prune stale remote-tracking branches. | No |
| `pull` | `mode?: "merge" \| "ff_only" \| "rebase"` (default `"merge"`) | `git/ops.rs::pull`: fast-forward when possible or merge, fast-forward only, or replay local commits on the upstream. | `rebase` only |
| `push` | — | `git/changes.rs::push`: push to the upstream, or publish and set upstream (`origin` or the first remote). No force. | Yes |
| `create_branch` | `name`, `at` (commit id), `checkout?: bool` (default `true`) | `git/ops.rs::create_branch`: create at a commit and optionally switch. | No |
| `switch_branch` | `branch` (local) | `git/ops.rs::switch` (History); the Branches menu uses `palette/sources.rs::switch_branch` for the same non-forced switch. | No |
| `checkout_remote` | `branch` (remote-tracking) | `git/refs.rs::checkout_remote`: create and switch to a local tracking branch. | No |
| `delete_branch` | `branch` (local) | `git/mod.rs::run` with the same non-forced `branch -d -- <branch>` as `git/refs.rs::remove_worktree`'s optional branch cleanup. The desktop currently exposes branch deletion there, not as a standalone Branches menu item. Git refuses a checked-out or unmerged branch under its normal rules. | Yes |
| `checkout_detached` | `commit` | `git/ops.rs::checkout_detached`: check out the commit without switching onto a branch. | No |
| `create_tag` | `name`, `at` (commit id), `message?` (default `""`) | `git/ops.rs::create_tag`: lightweight unless a nonblank annotation is given. | No |
| `push_tag`, `delete_tag` | `tag` | `git/ops.rs::push_tag` uses the desktop's default remote (`origin` or first); `git/ops.rs::delete_tag` deletes only the local tag. | Yes |
| `cherry_pick`, `revert` | `commit` | `git/ops.rs::cherry_pick`, `revert`: the desktop derives whether it is a merge and uses its first parent in that case. Revert adds a commit, not a history rewrite. | No |
| `reset` | `commit`, `mode: "keep_changes" \| "discard_changes"` | `git/ops.rs::reset`: desktop's mixed (`keep_changes`) and hard (`discard_changes`) modes. Both move HEAD; mixed leaves changes unstaged. | Yes |
| `reword` | `subject` | `history/ops.rs` reads `git/ops.rs::message` at HEAD, uses `gentle_core::git::ops::replace_subject` to keep its body, then calls `git/ops.rs::reword_head`. The index is not committed. | Yes |
| `add_remote` | `name`, `url` | `git/ops.rs::add_remote`: add one configured remote. Remote requests may add HTTPS or SSH destinations only, with no embedded password or token. No local paths, executable remote helpers or arbitrary transport options; apply the restriction to the effective destination if Git rewrites the URL. Listing remotes sends names, never URLs or credentials. | Yes |
| `lfs` | `action: "checkout" \| "pull" \| "push" \| "prune"` | `git/ops.rs::lfs`: checkout or download LFS objects, push all objects to the default remote, or prune local objects. `unsupported` if Git LFS is not installed. | `push` and `prune` |
| `continue`, `abort` | `operation: GitOperation` | `git/ops.rs::continue_in_progress`, `abort_in_progress`: require the same live operation; continue keeps Git's prepared message and opens no editor. Abort returns to the operation's starting state. | `abort` always; `continue` for `rebase` |
| `add_worktree` | `branch`, `new: bool`, `at?` (commit id, only with `new: true`; default HEAD) | `git/refs.rs::add_worktree` with its default sibling folder, then the normal agent tab open path in `workspace/worktrees.rs::open_create_worktree`. Returns `{path}` and the tab arrives in `agents_changed`. Custom destination paths are desktop-only. | No |
| `remove_worktree` | `path` (an exact current `worktrees` row), `deleteBranch?` (its exact branch name, not a boolean) | `git/refs.rs::worktree_removal`, `remove_worktree`, with the desktop's `workspace/worktrees.rs::remove_reviewed_worktree` checks for open tabs. Never force. Refuse dirty, main, locked or prunable worktrees; refuse if an unsaved editor or an active agent would have to be closed. When the optional non-forced branch deletion fails after removal, return `{warning, truncated?: true}`; do not retry removal. | Yes |
| `prune_worktrees` | `entries: [string]` (the complete `worktree_prune` result's entries, unchanged) | `git/refs.rs::prune_worktrees`: the desktop compares the confirmed list to a fresh dry run and refuses on a mismatch. An empty list does nothing. The same 64 KiB serialized array limit applies. | Yes |

Copying commit text and filtering history are client UI actions; Explain with the agent can use the existing `prompt` with the wording from `gentle_core::git::ops::explain_prompt`. Opening a local IDE is not a Git operation.

**Answers and refresh.** Mutations run one at a time for the same repository, including requests from different phones or linked worktrees; a competing request returns `not_ready`. The desktop uses the existing noninteractive Git execution (no credential or editor prompt on the phone). A successful mutation returns `{}` unless the table says otherwise. An operation Git refuses or fails (including a stale prune list or a mismatched in-progress operation) returns `git_failed` with the desktop's bounded diagnostic, stripped of credentials and terminal controls. If a command stops with conflicts, return `git_conflict` with `data: {inProgress: GitOperation | null, hasConflicts: bool}`. Stash apply/pop can leave unmerged entries without an operation to continue or abort; do not invent one. A commit followed by a failed push returns `git_failed` with `data: {completed: "commit"}`: the commit remains and the phone can offer only a new push. A timeout can return `not_ready` even if the operation later completes; a disconnect likewise does not undo work. Refresh before deciding whether to retry; never resend a mutation automatically.

After an action finishes, including a failure or conflict, the desktop refreshes its Git view. Subscribed agents whose compact Git state changed receive the existing `patch.git` (or a fitted `snapshot`), not a new event or an enlarged `Git` payload. The compact view may not change for index-only or ref-only updates; after the answer, the phone re-reads `git_status` and any open refs/log/diff needed, whether or not a patch arrived.

```json
{"id":"g1","method":"git_diff","params":{"agentId":"a3","path":"src/main.rs","mode":"staged"}}
{"id":"g1","result":{"kind":"text","patch":"diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-old\n+new\n"}}
{"id":"g2","method":"git_action","params":{"agentId":"a3","op":"pull","mode":"rebase"}}
{"id":"g2","error":{"code":"git_conflict","message":"Rebase stopped with conflicts.","data":{"inProgress":"rebase","hasConflicts":true}}}
```

### Pal

The phone shows the desktop's Osdy Pal in place of its own logo. The `pal` event says which Pal the desktop shows and what it plays; `pal_sprite` downloads a spritesheet. The phone's picker uses `list_pals` and `select_pal`; it cannot add, edit, hide, or turn Pals on or off. These methods and the event need authentication but not a subscription.

**Which Pal.** `pal` is the Pal the desktop has on screen: Pals turned on, the selection resolved as the desktop resolves it (the chosen Pal; without a match, the first imported or Codex Pal, since included Pals need an explicit choice), and its spritesheet loaded. Imported and Codex Pals count like included ones. It is `null` when Pals are off, nothing resolves, or the desktop can't load or read the sheet (a sheet over 16 MiB is not offered); the phone then shows its own logo. Where the Pal stands on the desktop (window or desktop placement, size, position) is not sent.

**Pose.** `pose` is the animation the desktop's Pal plays for every agent together when nobody drags it: `waiting` while any agent asks the person, else `review` during a review, `running` during a turn, `jumping` while subagents or background jobs run, `failed` for 4 seconds after a turn ends in an error, otherwise `idle`. Drags and look directions follow the desktop's pointer and are not sent. `row` is the pose's atlas row and `frames` how long each frame shows in milliseconds, one per column from column 0; the phone loops them. With reduced motion, the phone holds the first `idle` frame (column 0, row 0), as the desktop does.

**Atlas.** The sheet is 8 columns of 192×208-pixel cells: `version` 1 has 9 rows (1536×1872), `version` 2 has 11 (1536×2288, the last two are look directions). The poses use rows 0–8.

**Catalog.** `list_pals` reads the same ordered, deduplicated library as `features/pets/screen.rs` through `pets::packages`: visible included, imported, and Codex Pals, even when Pals are off. `selectedId` is the library's `Settings::pick` result (including the desktop's fallback), or `null` when nothing resolves; it is not the currently visible `pal`. A row with a missing, unreadable, invalid or over-16-MiB sheet still appears, with `preview: null`. Otherwise `preview` names its sheet and atlas version for `pal_sprite`; the picker can hold its first idle frame. There are at most 50 rows per page, fewer if needed to fit. Omit `cursor` for the first page and pass `nextCursor` back unchanged (absent on the last page). It is an opaque offset, at most 1024 UTF-8 bytes; a bad cursor returns `bad_request`. A library edit may move rows between pages. IDs are never shortened; an unrepresentable id (empty or over 512 UTF-8 bytes) is omitted, and `selectedId` is `null` if it cannot be represented. Names keep the first 512 UTF-8 bytes. An omission or a cut field sets `truncated: true`.

**Selection.** `select_pal` accepts one `palId`, exactly the id of a current library row, and returns that `selectedId`. As when clicking the library row, set only `settings.pet` to the chosen id via the desktop's settings update (`pets::set`), loading the sheet and saving in the same way; an unchanged choice is a no-op. This does not change whether Pals are enabled, placement, size or any other setting. The response acknowledges the in-memory settings update, not completion of asynchronous save or decoding. The existing `pal` event reflects any change to the live Pal once available, and may stay `null` while Pals are off. Unknown or no-longer-visible ids return `not_found`; a missing, empty or over-512-byte id or malformed params return `bad_request`. Both catalog methods return `not_ready` if the desktop library is unavailable. They take object params (omitted params to `list_pals` mean the first page), ignoring unknown fields.

**Spritesheet.** `sprite` is the SHA-256 of the sheet's bytes (lowercase hex); the phone keeps sheets by it and downloads only one it doesn't have. `pal_sprite` takes an object with `sprite` and `offset` (unknown fields are ignored) and returns the sheet's bytes from `offset`: at most 524288 per response, base64 in `data`, with `offset` echoed, `total` the sheet's size in bytes and `mime` its image type as detected from the bytes (`image/webp`, `image/png`, …). The phone asks again at `offset` plus the bytes received until it has `total`. The desktop serves the current `pal`'s sheet or a sheet of a current library entry with a preview, under the same 16 MiB limit. A hash that no longer names such a sheet returns `not_found`; refresh the catalog or use the latest `pal` event. An `offset` at or past `total`, a missing or empty `sprite`, or positional `params` return `bad_request`. Nothing else of the Pal's package, and no file path, reaches the phone.

```json
{"id":"s1","method":"list_pals","params":{}}
{"id":"s1","result":{"pals":[{"id":"osdy-bit","name":"Osdy Bit","preview":{"version":2,"sprite":"5f2b…e9"}}],"selectedId":null}}
{"id":"s2","method":"pal_sprite","params":{"sprite":"5f2b…e9","offset":0}}
{"id":"s2","result":{"data":"UklGRl6…","offset":0,"total":2669976,"mime":"image/webp"}}
{"id":"s3","method":"select_pal","params":{"palId":"osdy-bit"}}
{"id":"s3","result":{"selectedId":"osdy-bit"}}
{"event":"pal","data":{"pal":{"id":"osdy-bit","name":"Osdy Bit","version":2,"sprite":"5f2b…e9","pose":"running","row":7,"frames":[120,120,120,120,120,220]}}}
```

### Uploads

A phone attaches images and files to a `prompt` by uploading them first, in chunks that keep each frame under 1 MiB. Uploads require authentication and belong to the connection: their ids mean nothing on another connection.

1. `upload_begin` with the agent the prompt will go to, the file's name and its exact size. The desktop answers an `uploadId` and the `chunkSize`.
2. `upload_chunk` in order: each chunk's `offset` is the `received` the previous one returned (`0` first), carries at most `chunkSize` decoded bytes, and never goes past `size`. A gap, a repeated or past offset, data that isn't base64, an oversized chunk or one past `size` returns `bad_request` and changes nothing, so the phone can resend the right chunk.
3. `upload_end` once `received` equals `size` (earlier returns `bad_request`). The result says how the desktop will send it: `image` if the bytes are an image the desktop composer accepts (PNG, JPEG, GIF or WebP, detected from the bytes, not the name; BMP and TIFF are converted to PNG) of at most 20 MiB, otherwise `file`. `name` is the name the desktop stored, which may differ from the one sent (see below).
4. `prompt` with `attachments: [uploadId, …]`. The desktop sends it as its own composer does: images go with the message (a model without image input refuses them with `bad_request` and the desktop composer's warning, and nothing is sent); files are named by path in an `Attached files:` block after the text, which may be empty. Unknown, unfinished or another agent's uploads return `bad_request` and nothing is sent. Once the prompt is sent, its uploads leave the connection: they can't be referenced or cancelled again. If the prompt fails, they stay and the phone can send it again.

`upload_cancel` removes an upload that no prompt has carried yet. At most 8 uploads may wait for a prompt on a connection; another `upload_begin` returns `bad_request` until one is sent or cancelled. A desktop without a data folder, or one that can't write the upload, returns `not_ready`.

The desktop stores each upload under its data folder, in `remote-uploads/<connection>-<n>/<name>`, never at a path the phone chose. `name` keeps only the last `/` or `\` component of the phone's name, replaces control characters, line separators and `: * ? " < > |` with `_`, trims surrounding spaces and trailing dots, keeps at most 255 UTF-8 bytes, and becomes `attachment` when nothing is left (so `..` never names a folder).

**Retention.** An image's file is removed when the upload ends; the image stays in memory until the prompt is sent or the connection ends. When the connection ends, uploads no prompt carried are removed. Files a prompt carried stay for the agent to read; when remote access starts, the desktop removes whatever in `remote-uploads` is 7 days old or older.

```json
{"id":"r10","method":"upload_begin","params":{"agentId":"a3","name":"report.pdf","size":700000}}
{"id":"r10","result":{"uploadId":"u1","chunkSize":524288}}
{"id":"r11","method":"upload_chunk","params":{"uploadId":"u1","offset":0,"data":"JVBERi0xLjcK…"}}
{"id":"r11","result":{"received":524288}}
{"id":"r12","method":"upload_chunk","params":{"uploadId":"u1","offset":524288,"data":"…"}}
{"id":"r12","result":{"received":700000}}
{"id":"r13","method":"upload_end","params":{"uploadId":"u1"}}
{"id":"r13","result":{"kind":"file","name":"report.pdf","size":700000}}
{"id":"r14","method":"prompt","params":{"agentId":"a3","text":"Summarize this","attachments":["u1","u2"]}}
{"id":"r14","result":{}}
```

### Terminals

The phone uses the desktop's terminal panes: it opens a new one (a terminal tab on the desktop, visible there) or attaches to one already open, types into it and receives its output live. Why it works this way: [ADR-0006](adr/0006-remote-terminals.md). Every terminal method requires authentication; the phone asks for biometrics before `term_open` and `term_attach`.

- **Open.** `term_open` opens a terminal tab in the workspace, in the workspace's root, as the desktop's New Terminal does (on a project backend, the backend's shell). The result describes it; the phone attaches to it next. The new tab also reaches every phone through `agents_changed`.
- **Attach.** `term_attach` attaches the connection to the terminal and applies the phone's size. `snapshot` is ANSI text that, written into an empty emulator of `cols` × `rows`, redraws the screen: the last 1,000 lines of scrollback (none while the alternate screen is active), the visible screen, the cursor position and the modes the phone's emulator needs (alternate screen, cursor visibility, application cursor keys, bracketed paste). `offset` is the count of output bytes the terminal had produced when the snapshot was taken; output after it arrives as `term_output`. The desktop takes the snapshot once the shell has been silent for 200 ms, waiting at most 1 second, so the screen it draws holds every byte before `offset` (a shell that never pauses is attached after that second). The desktop can't ask its terminal whether it is halfway through an escape sequence, so silence is the boundary it uses: a program that pauses longer than that in the middle of a sequence, or one that leaves and re-enters the alternate screen within one burst of output, can leave stray characters or the wrong screen on the phone until it redraws. A pane closed while the phone waits answers `not_found`. Attaching again while attached replaces the stream with a fresh snapshot. If the result exceeds the 1 MiB frame limit, the desktop halves the scrollback until it fits; if the visible screen alone still exceeds the limit, it sends the visible screen as plain text (without colors or attributes), with the cursor and modes.
- **Input.** `term_input` writes `data` (UTF-8 text, as the emulator produces it, keys as their escape sequences) to the shell, at most 64 KiB. It requires the connection to be attached (`bad_request` otherwise) and makes the phone's size the terminal's size again if the desktop took it.
- **Size.** `cols` is 2 to 500 and `rows` 1 to 300 in what the phone sends; outside that, `bad_request`. Those bounds don't limit the desktop: `Terminal.cols`/`rows` and `term_size` report the pane's real size, which may be larger. The terminal has one size, the last one used: attaching, resizing or typing from the phone applies the phone's; using the pane on the desktop applies the desktop's. Attached phones learn a size change from `term_size`.
- **Detach and close.** `term_detach` stops the stream for this connection. Ending the connection, or revoking the device, detaches all its terminals; a terminal keeps running until its shell exits or someone closes it. `term_close` closes the pane as ⌘W does, ending its shell, and `term_exit` reaches every attached connection.
- **Output.** `term_output` carries the PTY's raw bytes, base64, at most 32 KiB decoded per frame, at most 30 frames per second per terminal per connection; bytes in between are combined, never dropped. If a connection falls more than 512 KiB behind, the desktop drops its pending output and sends `term_resync`; the phone calls `term_attach` again. A frame whose `offset` isn't where the previous one ended means the same. A phone that attached while a full-screen program had the alternate screen open also gets `term_resync` once the desktop's screen has left it, since its snapshot held no primary screen to return to.

```json
{"id":"r20","method":"term_open","params":{"workspaceId":"w1","cols":48,"rows":30}}
{"id":"r20","result":{"terminal":{"id":"t4","title":"zsh","cwd":"/Users/osdy/project","cols":48,"rows":30}}}
{"id":"r21","method":"term_attach","params":{"terminalId":"t4","cols":48,"rows":30}}
{"id":"r21","result":{"offset":512,"snapshot":"\u001b[H\u001b[2Josdy@mac project % "}}
{"id":"r22","method":"term_input","params":{"terminalId":"t4","data":"ls\r"}}
{"id":"r22","result":{}}
{"event":"term_output","data":{"terminalId":"t4","offset":512,"data":"bHMNCg=="}}
```

## Push notifications

With remote access enabled, each paired phone with an Expo token and no open authenticated connection gets one push when a dialog arrives (`needs_you`, including desktop-only dialogs) or a turn settles without being aborted (`finished`). The title is the owning workspace's name, and the body uses the recipient's registered language (“needs you” or “finished” in English, “te necesita” or “terminó” in Spanish).

Push `data` contains only the event kind and opaque routing IDs:

- `kind`: `needs_you` or `finished`.
- `device`: the recipient phone's paired device ID, the `device.id` returned by `pair` or `hello` on this desktop.
- `workspaceId`: the owning workspace's `id` from `list_agents`.
- `agentId`: the triggering agent's `id` from `list_agents`, present only if the agent is listed. Floating browser and canvas agents omit it.

No conversation text, dialog text, or agent output goes to Expo. The desktop checks eligibility again before each Expo request, skipping a phone if it connected, was revoked or its token changed, and stops sending if remote access is turned off. If Expo reports `DeviceNotRegistered`, the desktop clears the rejected token.

## Events

| Event | Data | When |
| --- | --- | --- |
| `agents_changed` | `Agents`: `{workspaces: [Workspace], groups: [WorkspaceGroup]}` | Tabs open or close, a title, light, mode, state or pending dialog changes, or a group is created, renamed, restyled, deleted, collapsed/expanded, or gains/loses a member. Empty groups count too. At most twice a second. |
| `snapshot` | `{agentId, epoch, omitted, items: [Item], activity?: Activity, git?: Git, composer?: Composer, accounts?: Accounts, review?: Review}` | After `subscribe`, and when the conversation is replaced (new `epoch`). `omitted` counts the earlier items left out (a snapshot holds the last 200). |
| `patch` | `{agentId, epoch, from, items: [Item], running, activity?: Activity, git?: Git, composer?: Composer, accounts?: Accounts \| null, review?: Review \| null}` | Replace the items from index `from` onward with `items`. `from` counts from the conversation's first item, including those a snapshot left out; a change that starts before the items the phone holds comes as a new `snapshot` instead. Ignore a patch whose `epoch` isn't the current one. A change to `running`, `activity`, `git`, `composer`, `accounts` or `review` alone sends a patch with an empty suffix starting after the last item. At most 10 patches per second per agent per connection; intermediate changes may be combined, but the latest state is sent. |
| `dialog_opened` | `{agentId, dialog: Dialog}` | A dialog or approval arrives, sent to every authenticated connection regardless of transcript subscriptions. |
| `dialog_closed` | `{agentId, requestId}` | Answered (here or on the desktop), timed out or cancelled, including when the agent exits or restarts. |
| `pal` | `{pal: Pal \| null}` | Right after `hello` or `pair` succeeds, then whenever the desktop's Pal, its spritesheet or its pose changes (see Pal), sent to every authenticated connection. The desktop looks about every 500 ms; only the latest state is sent. |
| `term_output` | `{terminalId, offset, data}` | Output of a terminal this connection is attached to: raw bytes, base64, starting at byte `offset` (see Terminals). |
| `term_size` | `{terminalId, cols, rows}` | An attached terminal's size changed (the desktop took it back, or another phone). |
| `term_resync` | `{terminalId}` | The connection fell behind, or it attached inside the alternate screen and that screen closed; call `term_attach` again. |
| `term_exit` | `{terminalId, code: number \| null}` | An attached terminal's shell exited or the pane was closed; the connection is detached. |

Phase 1 adds `activity` to the subscription's existing frames so it shares the conversation epoch, coalescing and frame fitting without a second stream. A supporting desktop includes it in every `snapshot`; a `patch` includes it only if the view changed since the last delivered frame. Replace all three lists when it appears; absence on a patch leaves them unchanged. On a snapshot, absence means the desktop does not provide live activity. An object with three empty arrays is a real empty view. The desktop samples the live state at subscribe and about every 500 ms thereafter. Old phones ignore the unknown field.

```json
{"event":"snapshot","data":{"agentId":"a3","epoch":2,"omitted":0,"items":[],"activity":{"subagents":[{"id":"task-2","name":"reviewer","label":"Review the login flow","status":"running","model":"example-model","lastStep":"writing","elapsedMs":4500}],"jobs":[{"id":"job-7","label":"cargo test","status":"running","startedAt":1730000000000}],"todos":[{"id":1,"title":"Run tests","status":"in_progress","note":"Check the core crate first"}]}}}
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":0,"items":[],"running":false,"activity":{"subagents":[],"jobs":[],"todos":[]}}}
```

Phase 2 adds `git` the same way: the branch and working-tree changes of the agent's `cwd`, as the desktop's branch label and change list last read them (at the agent's start, after a turn or a file edit, and when the desktop window is activated). A supporting desktop includes it in every `snapshot`; a `patch` includes it only if it changed since the last delivered frame, and its absence leaves the phone's copy unchanged. On a snapshot, absence means the desktop does not provide Git state. Old phones ignore the unknown field.

```json
{"event":"snapshot","data":{"agentId":"a3","epoch":2,"omitted":0,"items":[],"activity":{"subagents":[],"jobs":[],"todos":[]},"git":{"branch":"main","changes":[{"path":"src/main.rs","status":"modified","added":3,"removed":1},{"path":"logo.png","status":"added"},{"path":"notes.md","status":"untracked","added":12,"removed":0}]}}}
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":0,"items":[],"running":false,"git":{"branch":null,"changes":[]}}}
```

Phase 3 adds `composer` the same way: the model, thinking level, context use, compaction and plan limits the desktop's composer bar shows for the agent. A supporting desktop includes it in every `snapshot`; a `patch` includes it, whole, only if it changed since the last delivered frame, and its absence leaves the phone's copy unchanged. On a snapshot, absence means the desktop does not provide composer state. Old phones ignore the unknown field.

```json
{"event":"snapshot","data":{"agentId":"a3","epoch":2,"omitted":0,"items":[],"composer":{"models":[{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5","provider":"anthropic"},{"id":"gpt-5","name":"GPT-5","provider":"openai-codex"}],"model":{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5","provider":"anthropic"},"thinkingLevels":["off","minimal","low","medium","high"],"thinkingLevel":"medium","context":{"tokens":51234,"window":200000,"percent":26},"compacting":false,"plan":{"name":"plus","windows":[{"label":"5-hour limit","percent":42,"resetsAt":1730003600000},{"label":"Weekly · all models","percent":9}]}}}}
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":0,"items":[],"running":false,"composer":{"models":[{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5","provider":"anthropic"}],"model":{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5","provider":"anthropic"},"thinkingLevels":["off","minimal","low","medium","high"],"thinkingLevel":"high","context":{"tokens":51234,"window":200000,"percent":26},"compacting":true}}}
```

Phase 4 adds `accounts` and `review` the same way, but each only while the desktop has it: `accounts` while the agent's osdy-gentle extension publishes its Codex accounts feed, `review` while the agent's Gentle Shell offers the review switch and the desktop has read it. A `snapshot` without them means the phone hides that feature (or shows it as not available). A `patch` includes one, whole, only if it changed since the last delivered frame; `null` means it is no longer available, and absence leaves the phone's copy unchanged. Old phones ignore the unknown fields.

```json
{"event":"snapshot","data":{"agentId":"a3","epoch":2,"omitted":0,"items":[],"accounts":{"active":"Work account","accounts":[{"name":"Work account","active":true,"binding":"Daily","usage":"5h 68% left · weekly 91% left"},{"name":"Personal","active":false}]},"review":{"state":"enabled","scope":"default"}}}
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":0,"items":[],"running":false,"review":{"state":"enabled","scope":"default","changing":true}}}
{"event":"patch","data":{"agentId":"a3","epoch":2,"from":0,"items":[],"running":false,"accounts":null}}
```

## Types

**Activity:** `{subagents: [Subagent], jobs: [Job], todos: [Todo], truncated?: true}`. Each list keeps at most its first 32 desktop entries. Text is capped at 512 UTF-8 bytes, keeping the start. Subagent and job ids are opaque strings and are never cut; an entry with an empty or oversized id is omitted. `truncated` appears if a list or field was cut, an entry was skipped, or the upstream todo feed reported truncation. Activity is kept even when older transcript items must be omitted to fit the frame.

| Type | Fields |
| --- | --- |
| `Subagent` | `id`, `name` (the helper's role), `label?` (the short title the agent itself gave the helper: the explicit `label` argument of the agent's own successful `subagent_run` or `subagent_continue` call whose own result's `details.gentleAgents.taskId` is this `id`, in the current conversation, trimmed. A continuation labels the new task its result names, never the predecessor in its `task_id` argument. Omitted when there is no such call yet (a foreground run binds only once its result arrives), when the call failed, when the label is missing, blank or not a string, when the result is malformed, or when calls bound to the same id disagree. Never the helper's prompt or a title Gentle Shell derived from it, and never the Activity widget's label on its own; the desktop's own Activity tab is unaffected), `status` (as reported by Gentle Shell), `model?`, `lastStep?`, `elapsedMs?`. Elapsed is real run time as of the sample (final duration once the end time is known); omitted unless the desktop has a recorded start time. No limit is inferred. |
| `Job` | `id`, `label` (the command or display label), `status: "running" \| "exited"`, `startedAt?`, `endedAt?` (Unix milliseconds), `exitCode?` (integer or `null` if a code-less exit was explicitly recorded). Timestamps and exit code are omitted if unreported. Gentle Shell's job projection does not report cwd; the agent's cwd is not a substitute. |
| `Todo` | `id` (the backend's numeric task id), `title`, `status: "pending" \| "in_progress" \| "done" \| "blocked" \| "dropped"`, `note?`. Rows without an id or a supported status are omitted. |

**SubagentTool:** `{kind: "read" | "search" | "edit" | "command" | "delegate" | "web" | "other", state: "running" | "done" | "error"}`, one tool step of a subagent (see Subagent activity). `kind` is the desktop's own step category, the one its folded step summaries use; a tool it does not recognize is `other`. `state` is `running` while the step runs, `error` when it failed, otherwise `done`. The phone shows an unknown `kind` as `other`.

**Git:** `{branch: string | null, changes: [Change], truncated?: true}`. `branch` is `null` on a detached HEAD, outside a Git repository, or before the desktop's first read; outside a repository `changes` is empty. `changes` keeps the desktop's order and at most its first 100 entries. A branch name over 512 UTF-8 bytes keeps its start; a change whose path is over 512 bytes is omitted. `truncated` appears if the list or the branch was cut or a change was omitted.

| Type | Fields |
| --- | --- |
| `Change` | `path` (relative to the repository's top level, `/`-separated), `status: "modified" \| "added" \| "deleted" \| "renamed" \| "untracked"`, `added?`, `removed?` (line counts against `HEAD`; an untracked file counts its lines as added and `0` removed). Counts are omitted for binary files and when unknown. A rename lists its new path; a copy lists its new path as `added`. As in the desktop's change list, a merge conflict shows as the side's change (usually `modified`). |
| `Entry` | `name`, `kind: "dir" \| "file"` |

**FilePreview:** `{kind: "text", text: string, size: number, truncated?: true}` or `{kind: "binary", size: number}` (see Files).

**Git detail types** (on `git_*` requests only; the event's `Git` above is unchanged):

| Type | Fields |
| --- | --- |
| `GitHead` | `branch: string \| null`, `oid: string \| null` (full HEAD hash), `upstream: string \| null`, `ahead`, `behind` (counts, zero without an upstream), `dirty: bool` (any status entries). |
| `GitPath` | `path`, `oldPath?` (rename/copy source), `kind: "tracked" \| "untracked" \| "conflict"`, `index`, `worktree` (Git porcelain v2 X/Y codes; `.` unchanged and `?` for untracked), `staged?: {added, removed}`, `unstaged?: {added, removed}` (line counts omitted on either side when unknown or binary). |
| `GitOperation` | `"merge" \| "rebase" \| "cherry_pick" \| "revert"`, as detected by the desktop, preferring rebase over cherry-pick markers. |
| `GitCommit` | `hash`, `parents: [string]` (first parent first), `subject`, `author`, `time` (committer time, Unix seconds), `head: bool`, `refs: [{kind: "branch" \| "remote" \| "tag", name}]`, `coauthors: [string]`, `stat?: {files, insertions, deletions}` (omitted when unknown). |
| `GitCommitFile` | `path`, `oldPath?`, `status: "A" \| "M" \| "D" \| "R" \| "C" \| "T"`, `added?`, `removed?` (line counts, omitted when unknown or binary). |
| `branches`, `remote_branches`, `tags` row | `name` (e.g. `main`, `origin/main`, `v1.0`), `sha` (desktop's abbreviated display hash, not an action selector), `subject`, `current: bool`, `upstream: string \| null`, `ahead`, `behind`, `gone: bool` (upstream deleted). |
| `remotes` row | `{name}` (configured remote, not a remote-tracking branch). |
| `stashes` row | `name` (`stash@{n}`), `hash` (full stash object id), `branch: string \| null`, `message`. |
| `worktrees` row | `path` (desktop path; action selector only for a listed worktree), `head: string \| null`, `branch: string \| null`, `main`, `current`, `detached`, `bare`, `locked`, `prunable` (booleans), `status?: {changed, upstream?: {ahead, behind}}`. |
| `submodules` row | `path`, `sha`, `state` (Git's submodule status character), `describe?` (Git's commit description). |
| `worktree_prune` row | A string describing the metadata Git's dry run would remove, in output order. |

**Composer:** `{models: [Model], model: Model | null, thinkingLevels?: [string], thinkingLevel?: string, context?: Context, compacting: bool, plan?: Plan, truncated?: true}`.

- `models` lists the models the desktop's model picker offers, in its order (the selected model first), at most 200. `model` is the selected one, `null` when the agent hasn't reported it. Model ids and providers are never cut: a model whose id or provider is over 512 UTF-8 bytes is left out (and `model` is `null` if it is the selected one).
- `thinkingLevels` and `thinkingLevel` appear only when the selected model thinks, as the desktop shows the effort control only then. `thinkingLevels` lists the levels the model accepts, lowest to highest (at most 16), for example `off`, `minimal`, `low`, `medium`, `high`, plus `xhigh` or `max` for models that support them. `thinkingLevel` is the selected level.
- `context` appears when the desktop shows the context ring. `compacting` is `true` while a compaction (by `compact`, the desktop, or the agent itself) runs.
- `plan` appears when the selected model's provider reports subscription windows, the same windows the desktop's Usage screen shows for that provider. Legacy limit notices aren't included.
- Display text (model names, the plan name and window labels) keeps its first 512 UTF-8 bytes. `truncated` appears if a list or field was cut or an entry was left out.

| Type | Fields |
| --- | --- |
| `Model` | `id`, `name` (the picker's label), `provider?` (omitted when the agent reports none). Send `id` and `provider` back in `set_model`. |
| `Context` | `tokens?` (tokens in use), `window?` (the context window's size in tokens), `percent?` (integer percent used, as the ring shows it), `estimated?: true` (the numbers are compaction's estimate; the desktop prefixes them with `~`). Unknown numbers are omitted. |
| `Plan` | `name?` (the plan, such as `plus`), `windows: [PlanWindow]` shortest first, at most 16. |
| `PlanWindow` | `label` (in the desktop's language, such as `5-hour limit`), `percent` (integer 0–100 used), `resetsAt?` (Unix milliseconds; omitted when unknown). |

**Accounts:** `{active: string | null, accounts: [Account], claudeAccounts?: [Account], truncated?: true}`, the osdy-gentle extension's accounts feed as the desktop's account picker shows it. `accounts` holds the Codex rows and `active` is the active Codex account's name, `null` when none is. `claudeAccounts` holds the Claude rows, each with its own `active`, and is omitted while there are none (older desktops never send it); their `usage` is always absent. The lists keep the feed's order and at most its first 50 rows between them; `active` and each text keep their first 64 characters. `truncated` appears if a row or a text was cut. There are no ids, emails, plans or percentages: `usage` is the extension's own display text.

| Type | Fields |
| --- | --- |
| `Account` | `name`, `active: bool`, `binding?` (the model profile bound to the account), `usage?` (the extension's usage text, such as `5h 68% left`; omitted until it has one). Send `name` back in `switch_account` and `account_usage`. |

**Review:** `{state: "enabled" | "disabled" | "unknown", scope?: "default" | "global" | "repository", changing?: true}`, the review mode as the desktop's review chip shows it. `state` is whether reviews run for the agent's folder; `unknown` means Gentle Shell could not read it (it fails closed). `scope` is what decided it: nothing (`default`, on), the machine-wide setting (`global`, which wins over the repository's), or this repository's setting (`repository`); omitted when unknown. `changing` appears while a change is on its way to Gentle Shell.

**Subscription:** `{providers: [UsageProvider], others?: [string], loading?: true, error?: string, truncated?: true}`, the screen's Subscription tab. `providers` keeps the screen's order. `others` names signed-in providers without a usage endpoint (direct path only). `loading` appears while the Shell is still reading (or a requested refresh couldn't be sent yet), and `error` when subscription usage couldn't be read at all (`Could not read subscription usage`, in the desktop's language; see Privacy); both come only with an empty `providers`. An empty `providers` without them means no provider reported usage.

| Type | Fields |
| --- | --- |
| `UsageProvider` | `id` (the provider, such as `openai-codex`), `title` (the card's title, such as `ChatGPT · Codex`), `status: "ok" \| "loading" \| "pending" \| "stale" \| "signed_out" \| "failed" \| "unavailable"`, `plan?`, `message?` (the card's note, sign-in hint or error, in the desktop's language; an error reported in a provider's or the network's own words comes as `Usage could not be read for this provider.`), `fetchedAt?` (Unix milliseconds; only for `ok`), `refresh?: "unsupported" \| "out_of_scope"` (the Shell can't refresh this provider on request), `limits: [UsageLimit]`. `pending` and `stale` keep the last good limits when there are any; other statuses without data have empty `limits`. |
| `UsageLimit` | `name`, `limitReached?: true`, `windows: [UsageWindow]` |
| `UsageWindow` | `label` (as the meter shows it, in the desktop's language), `percent` (integer percent used, as the meter shows it; can exceed 100), `resetsAt?` (Unix milliseconds), `used?`, `budget?` (amounts, when the provider reports them) |

**Stats:** `{range: "all" | "30d" | "7d", totals: StatsTotals, daily: [StatsDay], models: [StatsModel], providers?: [StatsProvider], projects: [StatsProject], notes?: [string], truncated?: true}`, the screen's Local stats tab for `range`. `providers` appears only when Gentle Shell's aggregation reports it (Gentle Shell 5.0.0 on), as the screen shows that table only then. `notes` are what the screen says about rows the Shell left out or session files the scan skipped, in the desktop's language.

| Type | Fields |
| --- | --- |
| `StatsTotals` | `tokens`, `cost` (US dollars), `sessions`, `messages`, `activeDays`, `input`, `output`, `cacheRead`, `cacheWrite` (token counts) |
| `StatsDay` | `date` (`YYYY-MM-DD`, a local day on the desktop), `tokens`, `cost?` (omitted when the Shell's answer has no cost per day), oldest first |
| `StatsModel` | `name` (`unknown` when unreported), `provider?` (omitted when unknown), `messages`, `tokens`, `cost`, `share` (0–1 of the range's tokens) |
| `StatsProvider` | `name`, `messages`, `tokens`, `cost`, `share` |
| `StatsProject` | `name` (as the screen lists it; see Usage), `sessions`, `messages`, `tokens`, `cost` |

**Profiles:** `{profiles: [Profile], agents: [string], models: [ProfileModel], thinkingLevels: [string], default: string | null, session: string | null, pin: Pin | null, shown: string | null, piDefault?: Route, notices: [string]}`, the Profiles screen for the agent. `agents` are the table's agent rows in its order (the orchestrator is not one). `models` are the model picker's choices. `default` is the global default (the store's active profile), `session` the profile the agent's session is bound to. `pin` is `null` outside a Git worktree, where nothing can be pinned (Use in this repo is unavailable). `shown` is the profile the screen opens on (after an action, the one it shows then). `piDefault` is Pi's default orchestrator now, when known. `notices` are the screen's warnings, in the desktop's language. A result that cannot fit the frame limit returns `not_ready`.

| Type | Fields |
| --- | --- |
| `Profile` | `name`, `roles` (routed agents, as the list counts them), `default`, `session`, `pinned` (the repository's pin resolves to it), `declared` (the committed declaration names it), `mode: "organic" \| "full-delegation"`, `controlledEngineering: bool`, `routes: [RouteRow]` (the orchestrator first when routed, then agents in the store's order; a row without one inherits), `notes` (routes naming no agent, as the screen notes them) |
| `RouteRow` | `row` and the `Route` fields |
| `Route` | `model?` (`provider/model`), `thinking?` (one of `thinkingLevels`), `tier?: "fast" \| "standard"`; each omitted when it inherits |
| `ProfileModel` | `id` (`provider/model`, as routes and edits name it), `name`, `reasoning` (`false` offers only the `off` effort), `fast` (offers the Fast tier) |
| `Pin` | `local` (the clone pin's profile), `declaration` (the committed declaration's), `winner` (the one that applies here, local first); each `null` when absent, invalid or naming no profile |

**Pal:** `{id, name, version: 1 | 2, sprite, pose: "idle" | "running" | "waiting" | "review" | "jumping" | "failed", row, frames: [ms]}`. `id` and `name` are the `pet.json`'s id and display name (the id when it has none); `version` is its sprite version; `sprite` names the sheet `pal_sprite` serves; `pose`, `row` and `frames` are the current animation (see Pal).

**PalChoice:** `{id, name, preview: {sprite, version: 1 | 2} | null}`. `id` and `name` are as in `Pal`. `preview` can name a sheet even when the Pal is not selected or on screen (see Pal).

**Memory:** `{id, type, title, project?, scope?, topicKey?, revisionCount, createdAt, updatedAt, content?, truncated?}`, one Engram observation as the Memory screen shows it. `type` is Engram's type (such as `decision` or `bugfix`), `scope` its scope (such as `project` or `personal`); `project`, `scope` and `topicKey` are omitted when Engram reports none. `createdAt` and `updatedAt` are Engram's timestamps as it reports them. `content` comes only from `engram_memory`, keeping its first 16 KiB (cut at a UTF-8 boundary); `title` keeps its first 512 bytes. `truncated: true` appears when either was cut.

**SyncDone:** `{ok: bool, message: string, ignored?: string}`, the Memory screen's sync strip (see Engram).

**Preview:** `{id, url}`, a dev server the agent started: `id` is opaque, `url` the loopback `http` URL it printed (see Previews).

**Surface:** `{id, version, kind, title?, spec, closed?: true, export?: {svg?: string, mermaid?: string}, truncated?: true}`, one generative UI surface at one version (see Generative UI). `kind` is one of the `gentle_ui` kinds (`diagram` when the extension recorded none); `title` is omitted when empty; `spec` is the kind's spec as the extension recorded it (`null` when `closed` or `truncated`). `export` appears for the kinds the desktop exports, with the formats that rendered. `truncated` means the spec was left out to fit the frame.

**UiRef:** the `ui` field of `gentle_ui` tool items, `{id, action: "show" | "update" | "close", version?}`, and of `gentle-ui.event` message items, `{id, version, inserted?: true}` (see Generative UI).

**ImageRef:** `{id, mime, size}`, an image of a `user` or `tool` item: `id` is the SHA-256 of its bytes (lowercase hex), `mime` its type detected from the bytes, `size` its byte count; `transcript_image` downloads it (see Images).

**Agents:** `{workspaces: [Workspace], groups: [WorkspaceGroup]}`, the full inventory. On supporting desktops `groups` is present even when there are no groups.

**Workspace:** `{id, name, root, badge?: Badge, group?: string, tabs: [Tab]}`. `group` is the owning `WorkspaceGroup.id`; absent means ungrouped.

**WorkspaceGroup:** `{id: string, name: string, badge?: Badge, collapsed: boolean}`.

**Badge:** `{color?: string, icon?: string}`, what the person chose in the desktop's workspace badge picker. `color` is the chosen theme color as the desktop's current theme draws it, `#RRGGBB` in uppercase hex; it changes when the desktop's theme does. `icon` is the chosen icon's snake_case name (such as `folder`, `rocket`, `map_pin` or `graduation_cap`); a phone that doesn't know a name shows its default. Each attribute appears only when the person set it: an absent `color` means the desktop picks one from the name, and an absent `icon` means it shows the initials, so the phone keeps its own default for that attribute. `badge` is omitted when neither is set, as on older desktops.

**Tab:** `{id, title, started: bool, agents: [Agent], terminals?: [Terminal]}`. A tab split into several agent panes has several agents. A tab restored but not opened has `started: false` and no agents. `terminals` lists the tab's terminal panes, omitted when it has none.

**Terminal:** `{id, title, cwd, cols, rows}`, a terminal pane. `title` is the one the desktop shows (the shell's, or the program's while it sets one); `cwd` the folder it started in; `cols` and `rows` its current size. The id is opaque and lasts while the desktop app runs.

**Agent:**

```json
{
  "id": "a3",
  "title": "Fix the login flow",
  "cwd": "/Users/osdy/project",
  "state": "starting | ready | failed",
  "light": "needs_you | working | subagents | jobs | idle",
  "running": true,
  "mode": "normal | auto | yolo | super-yolo | null",
  "dialogs": []
}
```

`mode` is `null` when that agent's Gentle Shell doesn't report it. The ids (`Workspace.id`, `Tab.id`, `Agent.id`) are opaque and last while the desktop app runs; after reconnecting, the phone calls `list_agents` again.

**Session:** `{id, title, modified, messageCount?, tabId?}`. `title` is the conversation's name, or its first message when it has none. `modified` is ISO 8601 in UTC. `messageCount` is included when known. `tabId` is set when a tab already has it open, including a restored tab that has not started.

**Dialog:**

```json
{"id": "req-12", "kind": "select | confirm | input | editor", "title": "…", "message": "…", "options": ["…"], "placeholder": "…", "prefill": "…", "timeoutMs": 30000}
```

Only the fields of its `kind` appear: `message` for `confirm`, `options` for `select`, `placeholder` for `input`, `prefill` for `editor`. `timeoutMs` appears only when the agent set one. The desktop keeps the first 16 KiB of the title, message, placeholder, prefill and each option, cutting only at a UTF-8 boundary. If any field was cut, the dialog includes `truncated: true`; otherwise that field is omitted. The phone must not send back an editor value built from a truncated prefill.

If `dialog_opened` exceeds 1 MiB, the desktop halves the cap for every text field until the event fits, without dropping options. A dialog that still does not fit at a zero-byte text cap, or whose distinct options become identical after cutting, stays desktop-only: no open or close event and no inventory entry, but the agent still shows `needs_you`.

Inventory dialogs in `list_agents` and `agents_changed` may be cut harder than in `dialog_opened`, even to empty text, without dropping dialog IDs or options; use `dialog_opened` for the full available text and select replies.
If the inventory still cannot fit, `list_agents` returns `not_ready` and that `agents_changed` event is skipped.

For a truncated select, the phone sends the option text exactly as received and the desktop restores the original option before forwarding the reply. Editor and input values are forwarded unchanged.

**Item**, one conversation row (the wire form of `gentle_core::transcript`'s items):

| `kind` | Fields |
| --- | --- |
| `user` | `text`, `images?: [ImageRef]` (the attached images) |
| `assistant` | `blocks: [{type: "text" \| "thinking", text}]`, `streaming`, `error?` |
| `tool` | `callId`, `name`, `args` (pretty JSON as text), `status: "running" \| "done" \| "failed"`, `output`, `durationMs?`, `images?: [ImageRef]` (the images in its result), `ui?: UiRef` (`gentle_ui` calls: the surface it shows, updates or closes) |
| `shell` | `command`, `output`, `status: "running" \| "done" \| "failed"` |
| `notice` | `severity: "info" \| "warning" \| "error"`, `text` |
| `message` | `text`: a visible extension message or a command's output; `type?`: the extension's message type (`customType`, such as `gentle-jobs.notice`), absent for command output; `details?`: for the types the desktop draws as a card, only the fields its card shows (`gentle-jobs.notice`: `{gentleJobs: {label?, command?, status?, exitCode?, kind?, event?}}`; `gentle-agents.result`, `gentle-agents.message`, `gentle-agents.orchestrator-message`: `{gentleAgents: {agent?, status?}}`); `ui?: UiRef`: for `gentle-ui.event`, the surface and version it records |

A text over 16 KiB is cut and its item gets `truncated: true`, as does an item with more than 8 images (it keeps the first 8; see Images). Outputs (`tool` and `shell`) keep their end, where errors and summaries are; every other text keeps its start. A finished assistant message that only announced tool calls isn't sent, as the window doesn't show it either.

## Errors

| Code | Meaning |
| --- | --- |
| `bad_request` | Missing or malformed params, unknown group badge values, or an attempt to move a workspace to another window's group. |
| `unknown_method` | The desktop doesn't know the method. |
| `not_found` | The target doesn't exist or isn't available to this method (for example, an ignored file, missing Git worktree/ref, or Pal no longer in the library). |
| `not_ready` | The agent is still starting, unavailable, or couldn't receive the command; the desktop didn't answer a request in time; a preview's dev server isn't running; the tab must first be opened on the desktop to repair its saved layout; or the desktop can't currently read, run or fit the requested result (see the method). |
| `stale_request` | No dialog with that request id is pending for the agent. |
| `unsupported` | That agent's Gentle Shell doesn't support the action, or Git LFS is unavailable for an `lfs` action. |
| `git_failed` | A Git action failed or the desktop refused it; it can have partial effects (see Git). |
| `git_conflict` | A Git action stopped with conflicts; refresh Git status before continuing. |
| `unauthorized` | Any request before `pair` or `hello` succeeds. |
| `pairing_refused`, `pairing_expired` | See close code `4002`. |
| `unsupported_protocol` | See close code `4003`. |

## Compatibility

- **Within v1**, the desktop may add methods, events, fields and item kinds. The phone ignores events and fields it doesn't know, and shows an unknown item kind as a placeholder.
- **Newer methods on an older desktop:** a desktop without `usage_stats`, `new_session`, `get_profiles` or `profile_action` answers them with `unknown_method`; the phone then keeps the usage button, the new-session action and the profiles section and, when used, says to update the desktop. A desktop without the Pal never sends `pal` (and answers `pal_sprite` with `unknown_method`), so the phone keeps its own logo. A desktop without conversation images sends no `images` and answers `transcript_image` with `unknown_method`; the phone then shows an assistant Markdown image as its alt text and says to update the desktop. Older phones ignore `images`. A desktop without generative UI for the phone sends no `ui` and answers `genui_surfaces` and `genui_event` with `unknown_method`; the phone then shows `gentle_ui` items as ordinary tool steps and says to update the desktop. Older phones ignore `ui`.
- **Workspace groups on an older desktop:** the desktop omits `groups` and answers the four group methods with `unknown_method`. The phone shows the flat workspace list, hides every group action, and does not send the group methods. Older phones ignore `groups` and `Workspace.group`.
- **Subagent activity on an older desktop:** a desktop without it answers `get_subagent_activity` with `unknown_method`; the phone keeps the subagent row from `activity` and says to update the desktop for its steps.
- **Terminals on an older desktop:** a desktop without terminals sends no `terminals` and answers the `term_*` methods with `unknown_method`; the phone hides the terminal actions. Older phones ignore `terminals` and never receive terminal events, which only reach attached connections.
- **File, Pal and Git parity on an older desktop:** `read_file`, `list_pals`, `select_pal` and the `git_*` methods are additive; a desktop without them answers `unknown_method`. Keep the file tree, the live `pal` logo if offered, and the compact `git` feed if offered; say to update the desktop for the viewer, Pal picker or full Git controls. Older phones can still use `list_dir`, the live `pal`/`pal_sprite`, and `snapshot.git`/`patch.git` unchanged.
- **Removing something or changing its meaning** is a new version: the desktop answers older phones with `unsupported_protocol`, and the phone asks the user to update.
