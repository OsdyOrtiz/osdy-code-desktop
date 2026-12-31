# ADR-0012: One isolated assistant on the Database screen, that never runs SQL

- Status: accepted
- Date: 2026-12-31
- Affects: `features/database/agent`, `features/session/isolated.rs`, `core::sql::agent`, `pi_rpc::LaunchSpec::isolated`
- Revisits: [ADR-0011](0011-native-sql-server-client.md), which gave agents no access to databases. Every other agent, and phones, still have none

## Context

ADR-0011 left agents out until someone decided which connections, which statements and who confirms. The owner then asked for a chat that answers questions about the database, helps write queries and updates that the person always runs, and works with what is on the screen.

An ordinary agent doesn't fit. It has a shell and file tools, so it could reach a server by itself whatever its instructions say.

## Decision

### Three tools, and none runs SQL

| Tool | What it does |
| --- | --- |
| `db_screen` | Reads the shown query and how its last run ended |
| `db_schema` | Reads the structure of that query's database, from what the app already read for completion |
| `db_write` | Writes in the editor: a new query, an insertion, or a replacement the person can undo |

There is no request for running anything. A replacement is refused if the script changed since the assistant read it, or if it holds a password.

### Structure and script always; rows and messages only when shared

What a tool returns goes to the model's provider.

| It can read | When |
| --- | --- |
| The connection's name (its server, without one), version, production mark and current database | Always |
| The shown query's name, script and selection, and the other open queries' names | Always |
| Tables, views, procedures and functions, with their columns, types, keys and foreign keys | Always |
| How the last run ended: time, error number, count of messages, and each result's row count and column names | Always |
| Rows of the shown result: a sample of at most 50 | After **Share** |
| The server's messages, which can quote values | After **Share** |

A share is for that result, or that run's messages, and ends with another run or **Stop sharing**. What the assistant already read stays in its conversation, on disk too.

"Script" means everything in the editor. A value written in a `WHERE`, or a script with data sent to the editor, is read without Share; the form that generates it says so. Passwords go as asterisks where the script announces them. One that nothing announces can't be told from any other text.

### Isolated by what starts, not by instructions

1. **Launch:** `--no-extensions --no-mcp --no-skills`, `--tools` with the three names and `--extension` with the app's own file, `gentle-database.ts`. The app's other extensions and instructions are left out. `GENTLE_SHELL_ARGS` with anything but the launcher's home options stops it.
2. **Handshake:** the extension writes which tools are active, and the app sends nothing until they are exactly the three.
3. **Every call:** the extension blocks any other tool, answers `user_bash` with a refusal, and replaces the system prompt.
4. **The app's side:** the composer refuses `!`, `/` commands, files and images, and no automatic title is asked for, since an ordinary session would write it.

If a step fails, the chat doesn't start. It never falls back to an ordinary session.

### Only on this computer

With agents on WSL or behind a command it doesn't start: that launch gives every agent the app's extensions.

## Consequences

- **Good:** nothing the model says or reads, a hidden instruction in a comment included, can run SQL. The worst is misleading text, in the chat or in the editor, where the person reads it and the guards ask before what they can recognize as dangerous.
- **Good:** connection passwords still never leave the system's credential store for a file or a model.
- **Bad:** it isn't an operating system sandbox. The process runs as the user, and the isolation rests on Gentle Shell honoring those options and hooks.
- **Bad:** a model that comes from an extension isn't available there: the person chooses another.
- **Bad:** structure and scripts leave the computer without asking each time, once the person writes to it.

## Rejected

- **An ordinary agent with the database tools added**, as the canvas has: it keeps its shell and files.
- **Leaving the other tools out of the prompt only:** they would still answer a call.
- **Rows always, or never:** the person chooses, result by result.
- **Falling back to an ordinary session** when the extension doesn't load.
