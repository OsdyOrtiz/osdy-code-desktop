# ADR-0011: A native SQL Server client on Microsoft's Rust driver

- Status: accepted
- Date: 2026-12-30
- Affects: `core::sql`, `features/database`, the title bar and the window's layout, the Linux build and runtime libraries

## Context

People who work with agents on a project often need its database next to them: run scripts, look at tables and procedures, create and restore databases, manage logins and permissions. They used SQL Server Management Studio for it, which only runs on Windows.

## Decision

### SQL Server only

Everything asked for (logins, server roles, Programmability, backup and restore) is SQL Server's own. There is no engine abstraction: a second engine would need its own catalog, scripts and guards, and nobody asked for one.

### Microsoft's `mssql-tds`

It is Microsoft's own driver in Rust, from crates.io, and gives what a script editor needs: several results per batch, going on after an error, server messages and cancelling. `tiberius` is more used but doesn't hand over `PRINT` and informational messages. ODBC would ask every person to install a driver.

It needs Tokio, and the app doesn't use it: each connection has a thread with its own single-threaded runtime (`driver.rs`), and the rest of the app sees channels.

### Script first

Every form writes a script, shows it and runs that text. Passwords are the one difference: masked in what is shown, real in what is sent. The SQL is written by pure functions in `core::sql`, where names and values can only enter quoted, and tested as exact text.

### One place for the app, not a tab of a project

A server belongs to no project, so Database is a screen of the window, outside every workspace, that a switch in the title bar shows instead of the projects. It was first built as a workspace pane: closing a tab, a workspace or a worktree then had to ask about databases, and a phone could see it. The screen stays alive while hidden, and can move to a window of its own.

### A connection per job

Each query, the object explorer and each open form have their own connection. Two scripts run at once, a transaction belongs to one query, a long script never blocks the tree, a form never changes a script's session, and closing a form ends only its work. The driver never reconnects by itself: that would silently lose an open transaction.

### Guards are a help, not a permission system

The editor asks before running a script with a `DROP`, a `TRUNCATE`, a `RESTORE`, or a `DELETE` or `UPDATE` without `WHERE`, except on temporary tables and procedures and for `DROP MEMBER`, which only takes someone out of a role; and, on a connection marked as production, anything that isn't only reading. The restore form asks for the database's name when it would replace one. The editor's guard reads the script's text, so it can't see inside dynamic SQL or a procedure. The server's permissions are the real limit.

### An open transaction is work

The screen shows when a script leaves a transaction open. Closing its query, disconnecting or quitting would undo it, so they ask first.

### Nothing for agents or phones

Agents and paired phones get no database access. Giving it needs its own decision about which connections, which statements and who confirms (one isolated assistant: see [ADR-0012](0012-isolated-database-assistant.md)).

## Consequences

- **Good:** the same screen on macOS, Windows and Linux, with SQL and Windows / Active Directory sign-ins.
- **Good:** TLS comes from the system on macOS and Windows.
- **Bad:** Linux builds need OpenSSL's headers and running needs OpenSSL 3.
- **Bad:** the driver is young (0.5). It closes the connection when a batch runs more than 10,000 statements in a row that answer nothing; the screen says so.
- **Bad:** it hands over messages when a statement ends, not while it runs, so the progress of a backup is asked for on another connection.
- **Bad:** it keeps the password in memory while a connection is open.

## Not now

- Other engines, SSH tunnels, Microsoft Entra sign-in, editing rows in the grid (since added), execution plans.
