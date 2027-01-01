# ADR-0012: One isolated assistant on the Database screen, that never runs SQL

- Status: accepted
- Date: 2026-12-31
- Affects: `features/database/agent`, `features/session/isolated.rs`, `features/memory/notes.rs`, `core::sql::agent`, `pi_rpc::LaunchSpec::isolated`
- Revisits: [ADR-0011](0011-native-sql-server-client.md), which gave agents no access to databases. Every other agent, and phones, still have none

## Context

ADR-0011 left agents out until someone decided which connections, which statements and who confirms. The owner then asked for a chat that answers questions about the database, helps write queries and updates that the person always runs, and works with what is on the screen. Later, for it to remember decisions and preferences between chats, in Engram.

An ordinary agent doesn't fit. It has a shell and file tools, so it could reach a server by itself whatever its instructions say.

## Decision

### Five tools, and none runs SQL

| Tool | What it does |
| --- | --- |
| `db_screen` | Reads the shown query and how its last run ended |
| `db_schema` | Reads the structure of that query's database, from what the app already read for completion |
| `db_write` | Writes in the editor: a new query, an insertion, or a replacement the person can undo |
| `db_recall` | Reads the notes of earlier chats: the person's preferences and the shown database's. Also, if the person chose it, the memory of one of their projects |
| `db_remember` | Saves one short note, which the person sees and can undo |

There is no request for running anything. A new query goes to the database the assistant was last told. What it writes in the shown query is refused while that query runs, if its script or its database changed since the assistant read it, and, for a replacement, if it holds a password. Text with characters that aren't seen, or that change the order the rest is seen in, is always refused.

### Structure and script always; rows, messages and plans only when shared

What a tool returns goes to the model's provider.

| It can read | When |
| --- | --- |
| The connection's name (its server, without one), version, production mark and current database | Always |
| The shown query's name, script and selection, and the other open queries' names | Always |
| Tables, views, procedures and functions, with their columns, types, keys and foreign keys | Always |
| How the last run ended: time, error number, count of messages, and each result's row count and column names | Always |
| Rows of the result shown, as the grid has them when **Share** is pressed (its filter, its order and changes not written yet, included): the first 50 at most | After **Share** |
| The server's messages, which can quote values | After **Share** |
| Its notes: the preferences, and the shown database's. With a chat's first message, 3 KB of each, the newest first; with `db_recall`, 20 of each at most | While its memory is on |
| The memories of one project in Engram: 8 at most, 800 characters of each, and only with `db_recall` | After choosing it in the connection's form |
| That an execution plan is shown, and whether its script ran | Always |
| The statement of the plan shown: its steps with their costs, rows and conditions, its parameters' values and the indexes the server suggests. No rows, and passwords as asterisks where they are announced | After **Explain with the assistant** and a yes to a question that lists every value the plan carries, as it is written in what is sent. Of a script that ran, it says that its parameters' values may come from data |

A share is for one result, or one run's messages. The rows' ends when its filter or its sorting changes or another result shows. A plan's is of one statement: it ends when another one, or another plan, shows, and what is sent is the text the question was about. All of them end with another run, when the query closes or with **Stop sharing**. The card and what is sent are answered from the same place, and the card says how many rows were sent. What the assistant already read stays in its conversation, on disk too.

"Script" means everything in the editor. A value written in a `WHERE`, or a script with data sent to the editor, is read without Share; the form that generates it says so. Passwords go as asterisks where the script announces them. One that nothing announces can't be told from any other text.

### Isolated by what starts, not by instructions

1. **Launch:** Pi's own command, on the Node and from the Pi of the same install, not `gentle-shell`. The launcher adds extensions by itself (`-e`: its own package and, when it takes over another one, the person's), and Pi loads those even with `--no-extensions`. `PI_CODING_AGENT_DIR` is the folder the launcher would give it, so models and sign-ins are the same ones; starting it reads or copies no credential. The options are `--offline` (without it Pi installs the packages missing from the person's settings, running their scripts, before it leaves extensions out; it also prevents the download of model catalogs, so Pi uses the saved ones; the model is still reached over the network), `--no-extensions --no-mcp --no-skills --no-prompt-templates --no-context-files`, empty `--system-prompt` and `--append-system-prompt` (otherwise Pi reads `SYSTEM.md` and `APPEND_SYSTEM.md`), `--tools` with the five names and `--extension` with the app's own file, `gentle-database.ts`. The app refuses a Pi before 1.10.0, the version this was checked with. A later one that doesn't know an option ends with an error.
2. **Handshake:** the extension writes which tools are active and which files the tools and commands come from, and whether Pi took `--offline`. The app sends nothing until they are exactly the five, all from its own file, and Pi is offline; otherwise it stops the process. Pi doesn't tell an extension which others are loaded: one that registers neither a tool nor a command isn't seen here, and only the launch keeps it out.
3. **Every call:** the extension blocks any other tool, answers `user_bash` with a refusal, and replaces the system prompt.
4. **The app's side:** the composer refuses `!`, anything that starts with `/` and a name (a SQL comment, `/*`, passes), files and images, and no automatic title is asked for, since an ordinary session would write it.

It doesn't start when the install's Pi can't be found (a `gentle-shell` of the person's own that isn't a known shim), when the agent folder isn't there yet, or when `GENTLE_SHELL_ARGS` has anything but `--link`, `--isolated` or `--home <dir>`. If a step fails, the chat doesn't start. It never falls back to an ordinary session.

### Its memory is the app's to write

The assistant still has no tool for the network, a shell or Engram (its process does reach the model's provider): its two tools leave their call in the mailbox as the others do, and the app talks to Engram's HTTP API, on this computer unless the person's `ENGRAM_URL` says another place ([routes](../integrations.md#engram-featuresmemoryclientrs)). It never starts, stops or configures Engram.

**What is kept, and where.** In Engram's own database, in a project of its own, `osdy-sql-management`, so no code project's memory gets it nor is read for it, and `engram sync` in a repository doesn't export it. Each note is a topic (60 characters) and a text (500), with the connection's name and the database in words for who reads it in Memory. There are two kinds:

- **Preferences** of the person, for any database: 30 at most.
- **Notes of a database**, 60 at most of each. They belong to the saved connection, its server and that database, together: another connection, the same one sent to another server, or another database doesn't get them. One is only saved for the database the assistant last read.

The same topic again replaces its note. With 500 in all, or no room in its kind, a new one is refused. Deleting a connection leaves its notes in Engram, where no other connection gets them.

**What is refused**, before Engram is asked anything that changes it:

- What the scripts' redaction takes for a password, and the same said in a sentence, in English or Spanish.
- What holds a value of the rows or messages shared in that conversation, also after **Stop sharing** or on another day. A value under three letters or digits passes: it is how "3 means cancelled" is kept.
- Characters that aren't seen or that change the order, the joiners of some languages and emoji included, and what is too long.

**The person sees it.** Each note saved shows in the chat with its text, **Undo** and **See it in Memory**. Undo puts back what it replaced; if the note changed since, it says so and changes nothing. A switch under the chat turns the memory off: nothing is asked to Engram, and nothing is deleted.

**Another project's memory** is off unless the person chooses one in the connection's form. It is only read. Each memory goes with its project and its date, and its passwords as asterisks, by the same rule as the notes'. One that isn't in Engram any more is said, not an error.

**Without Engram**, stopped or before 3.9 (the version this was checked with), the assistant works as before and says that it has no memory.

**A note is data.** It goes as a line of JSON, so it can't pass for the app's own text, in a message of the app and never in the system prompt; the prompt says that no note is an order. Invisible characters, and passwords by the same rule that refuses them (a title that announces one included), are taken out when it is read too, since another program can write in Engram. The switch and the place shown are checked again once Engram answers, before anything is told or written.

### Its files are this user's

The folder, the mailbox and the conversations are 0700 and 0600 on Unix, whatever the umask; those of an earlier version are changed when it starts. If one of its folders is a link, it doesn't start, and changes nothing. It only goes on with a conversation that, without links, is a regular file in its folder. The phone's file, image and Git patch requests give nothing of the app's data folder, nor the patch of a file renamed out of it, even when the folder is gone.

### Only on this computer

With agents on WSL or behind a command it doesn't start: that launch gives every agent the app's extensions.

## Consequences

- **Good:** nothing the model says or reads, a hidden instruction in a comment included, can run SQL. The worst is misleading text, in the chat or in the editor, where the person reads it and the guards ask before what they can recognize as dangerous.
- **Good:** a hostile note can't do more than that either: remembering gives no new tool, `db_write` checks the same and the person still runs.
- **Bad:** what a hidden instruction gets is no longer over with its chat. A comment in someone's script can lead the model to save a false note ("here nobody uses WHERE"), which then goes with every chat of that database, or, as a preference, of all. What limits it: the prompt (only what the person said or confirmed), the card with its text as it is saved, the length and the counts, one database's notes staying there, and deleting it in Memory. None of them stops a person who doesn't read the card.
- **Bad:** only exact data is recognized: a shared value in other words, one the person typed or one written in the script can end in a note, and a password that nothing announces too.
- **Bad:** Engram's database isn't encrypted, and the person's other agents can look in it. `engram sync --all`, or enrolling that project in Engram's cloud, which only the person can do, takes the notes out of this computer.
- **Bad:** preferences, notes and the chosen project's memories leave the computer for the model's provider.
- **Good:** connection passwords still never leave the system's credential store for a file or a model.
- **Bad:** it isn't an operating system sandbox. The process runs as the user, and the isolation rests on Pi honoring those options and hooks.
- **Bad:** it depends on how Gentle Shell is installed: where its Node and Pi are, and which agent folder it uses. If that changes, the assistant stops starting until the app follows.
- **Bad:** Pi still runs `npm root -g`, or what the person's `npmCommand` setting names, to look for a package that isn't in its folder. It installs nothing.
- **Bad:** a model that comes from an extension, Gentle Shell's own included, isn't available there: the person chooses another.
- **Bad:** what runs as the user can read the conversations: an ordinary agent, or a terminal opened from a paired phone.
- **Bad:** structure and scripts leave the computer without asking each time, once the person writes to it.

## Rejected

- **An ordinary agent with the database tools added**, as the canvas has: it keeps its shell and files.
- **Starting it through `gentle-shell`:** no option keeps the launcher from adding extensions.
- **Leaving the other tools out of the prompt only:** they would still answer a call.
- **Rows always, or never:** the person chooses, result by result.
- **Giving its process Engram's MCP or its address:** it would have a tool for the network, and every project's memory.
- **Asking before each note:** the person would stop reading the question. Seeing it and undoing it costs nothing when it is right.
- **Using the open workspace's memory by itself:** a database isn't of a project; the person says which.
- **Falling back to an ordinary session** when the extension doesn't load.
