# ADR-0013: An anonymized copy is a new database, filled from a temporary one through tables of equivalences

- Status: proposed
- Date: 2027-01-01
- Affects: `core::sql::anonymize` (new), `core::sql::{dump, table_script, scripts}`, `features/database/anonymize` (new), `features/database/store.rs`
- Builds on: [ADR-0011](0011-native-sql-server-client.md) (T-SQL over TDS, nothing installed on the server). [ADR-0012](0012-isolated-database-assistant.md) doesn't change: the assistant gets none of this

Marks: **[K]** known or documented. **[E3]** believed, to be checked by experiment 3 before writing code. **[D]** a decision, not a fact about the server.

## Context

A developer takes a production backup to a test server and wants to work without leaking real data, customers' above all. SQL Server 2012 and later, tested on 2022.

Two failures matter, in this order:

1. Real data is left in the result and nobody knows.
2. An existing database is lost or harmed.

The person approved the screens (`design/database-next-tools/06-anonimizar.html`) and three later changes: invented addresses look real, identity numbers keep their format and stay unique where they were, and the temporary copy with real data may exist while the columns are decided and is dropped by itself at the end.

Everything follows one rule: **the new database has only what the app wrote on purpose.** What the app doesn't know how to copy is absent and listed. It is never present and unnoticed.

## Decision

### The databases of a run

`run` is a random GUID. `xxxxxxxx` is 8 random hex digits, from the app's `getrandom`.

| Database | What it has | Ends |
| --- | --- | --- |
| `<source>_datos_reales_xxxxxxxx`, the **temporary** one | From a `.bak`: the restored copy, plus our schema `osdy_anon`. From a live database: only `osdy_anon` | Dropped at the end, or when cancelled |
| `<source>_foto_real_xxxxxxxx`, only from a live database | A database snapshot: the source as it was at one moment, read-only | Dropped with the temporary one |
| The **new** one, with the person's name | Structure and changed data | Stays |

The equivalences (real value → invented value) live in `osdy_anon`, so they hold real data. They are never in the new database nor in a `#table`.

### Order of a run

1. **Write the local record** (below), then restore or take the snapshot, then mark.
2. **Classify** with a sample. The person decides every column.
3. **Prepare**: build the equivalences, then look for everything that would fail or leak. Nothing of the new database exists yet, so a finding costs nothing: its column goes back to "Sin decidir" with its reason.
4. **Review**: what is changed, what isn't copied, the findings, the space, the script.
5. **Create** the new database, closed to others and marked as unfinished.
6. Schemas, types, sequences, the functions that tables use, and the tables, each with its clustered index only.
7. **Fill**: one `INSERT … SELECT` per table.
8. Other keys and indexes, then checks and foreign keys, then views, procedures, functions and triggers.
9. **Check** in the new database.
10. Drop the temporary ones, after proving which they are. Open the new one to everyone and remove its mark.

Step 8 comes after the data so triggers don't fire, no order of the tables has to satisfy the foreign keys, and the indexes are built once.

---

## 1. Structure: the existing script generator

[D] `core::sql::dump` already orders objects by dependency, writes modules, and names what it leaves out (`LeftOut`). It is reused with another data step. Two changes:

- `table_script::Parts` gives the clustered key or index apart from the other keys and indexes. Today `PRIMARY KEY` and `UNIQUE` go inside `CREATE TABLE`.
- `Dump` gets a data step that hands over the table instead of reading its rows.

| Rejected | Why |
| --- | --- |
| `DBCC CLONEDATABASE` | From 2012 SP4, 2014 SP2 and 2016 SP1 [K]. It brings everything and we would have to remove what is real: histograms (`NO_STATISTICS` from 2016 SP1), Query Store, users and permissions. What a later version adds would come without notice. It needs `sysadmin`, and Microsoft doesn't support the result as an ordinary database [K] |
| Changing the restored copy in place | The old values stay in the log, ghost records, free space inside pages (a `.bak` takes whole allocated pages), version store, statistics and Query Store [K] [E10]. No statement cleans all of them for sure |
| `SELECT … INTO` | It loses keys and defaults, and can't be told which type to keep for changed columns |

### What happens to each thing

"Listed" means on the Review screen, under "No se copia", before **Empezar**, and again in the report.

| Thing | In the new database |
| --- | --- |
| Identity | Values kept with `IDENTITY_INSERT`, then `DBCC CHECKIDENT (…, RESEED, last_value)` when `sys.identity_columns.last_value` isn't `NULL` [E13] |
| `rowversion` | Made again by the server. A `binary(8)` elsewhere that saved one no longer matches: listed |
| Computed columns | Never inserted. The server computes them from the changed values |
| Sequences | From their current value, as the generator writes them today |
| Alias types | Copied |
| Table types | The generator doesn't write them. They and the modules that use them: listed |
| Synonyms, and modules naming another database or server | Copied and listed: on this server they may point to a database that exists |
| Checks, defaults, filters of indexes, computed definitions, modules | Copied as they are. Their string literals are compared with the real values (section 4) |
| Sparse, compression, filegroups, partitions, `NOT FOR REPLICATION` | The table is copied plain and whole. Listed. A table with a column set or over 1,024 columns can't be created: see "Not supported" |
| Columnstore, XML, spatial, full-text and hash indexes, indexes of views | Not created, listed |
| Temporal | The current table, as an ordinary one, its period as two `datetime2`. The history table isn't copied: it repeats personal data. Listed |
| XML schema collections | The column becomes untyped `xml`, listed |
| FILESTREAM | An ordinary `varbinary(max)`, listed. The restore already fails where FILESTREAM is off [K] |
| Masked columns (DDM) | Without the mask. As owner the login reads the real value, so the column is classified like any other |
| Cell encryption (`ENCRYPTBYKEY`) | It is `varbinary`: undecided, as any binary. Keys and certificates aren't copied |
| Always Encrypted | The app can't read the value. The only rule offered is Vaciar, and the column is created without encryption |
| Extended properties | Not copied: descriptions are free text. Listed |
| Users, roles, permissions, security policies, CDC, change tracking, Query Store, statistics, Service Broker, assemblies | Not copied, listed |
| Encrypted modules, or ones renamed with `sp_rename` | As today: not written, or with the old name. Listed (`Hidden`, `OtherName`) |
| Options of the database | Collation and compatibility level. The others are the server's defaults: listed in one line |

**Not supported, and so absent with their rows:** memory-optimized tables (a transaction that reads one can't write in another user database, error 41317 [K]), graph, external and ledger tables, FileTables, tables with columns of CLR types of their own, and tables this script can't create. If a foreign key points to one, that key is listed too.

They are listed on the **first** screen where they are known (Columns), not only in Review: the person may not want to go on. `special_tables` and `special_columns` in `dump.rs` already find most.

A module that fails to create, for what was left out or because it was already broken, doesn't stop the run: it is reported at the end by name and error number. Everything else that fails stops it.

---

## 2. The change of values

### Where: in the server, one `INSERT … SELECT` per table

[D] Rows never travel to the app. The same type is copied from side to side, so nothing is lost in text, `sql_variant` and `geography` included.

Rejected: **streaming rows through the app**. All of the real data would cross the network and this computer's memory, slower, and every type would need a literal. **Scalar functions, as the drawing shows (`[anon].[Numero]`)**: a call per row, no parallel plans before 2019, and the functions would live in the new database.

### How: equivalences drawn at random, not a hash with a key

[D] Before filling, the app gathers the distinct real values of each kind and gives each one a random invented value. Filling a table is a join with that list.

| | Equivalences | `HASHBYTES` with a secret |
| --- | --- | --- |
| Secret | **There is none.** Each value is drawn with `CRYPT_GEN_RANDOM`. Dropping the temporary database makes it irreversible | Whoever gets the key can try every identity number in minutes: there are few |
| Where a secret would show | Nowhere | `sp_executesql` parameters: compiled values in the plan cache and Query Store. `CONTEXT_INFO`: `sys.dm_exec_sessions`. Variables: actual plans and Extended Events. A `#table`: pages of `tempdb`. `SESSION_CONTEXT` is the best place, and isn't there before 2016 [K] |
| Unique values | Checked before writing anything | Needs a cipher that keeps the format, written by us in T-SQL |
| Never another real value | An anti-join | Can't be promised |
| Final check | The list of real values is already there, whole and indexed | It would have to be built anyway |
| Cost | One more read of each table with changed columns, a join per changed column, and space | A single pass, more CPU |

Each run invents other values (L3). Inside a run, the lists are kept with the temporary copy: a retry uses the same ones unless a decision changed. It still fills from the first table, as there is nothing to prove which half-done tables are right.

### Tables in `osdy_anon`

One pair per kind: `number`, `phone`, `email`, `name`, `given`, `surname`, `company`, `address`. And `day` for dates, `word` for the lists, `n` with the integers from 1 to 400.

```sql
CREATE TABLE osdy_anon.number (
    original nvarchar(400) COLLATE Latin1_General_100_BIN2 NOT NULL PRIMARY KEY,
    canon    varchar(64)   COLLATE Latin1_General_100_BIN2 NULL,  -- see "same value"
    zeros    int           NULL,
    how      tinyint       NULL,      -- 0 invented, 1 may coincide with a real one, 2 kept (only zeros)
    fresh    nvarchar(400) COLLATE Latin1_General_100_BIN2 NULL);
CREATE TABLE osdy_anon.number_canon (
    canon   varchar(64) COLLATE Latin1_General_100_BIN2 NOT NULL PRIMARY KEY,
    pattern varchar(64) COLLATE Latin1_General_100_BIN2 NULL,
    cap     decimal(38, 0) NULL,      -- the smallest maximum of the integer types it is in
    seed    binary(64) NULL,
    round   int NULL,
    how     tinyint NOT NULL DEFAULT 0,
    fresh   varchar(64) COLLATE Latin1_General_100_BIN2 NULL);
```

The other kinds have the same shape. Their `canon` is `nvarchar(400)`, in the collation said below, and a `room` (the shortest column the value is in) takes the place of `cap`.

Each table is read once per kind, whatever its columns:

```sql
INSERT INTO osdy_anon.number WITH (TABLOCK) (original)
SELECT d.v
FROM (SELECT DISTINCT x.v
      FROM [dbo].[Clientes] AS s
      CROSS APPLY (VALUES
          (CONVERT(nvarchar(400), s.[RTN]) COLLATE Latin1_General_100_BIN2),
          (CONVERT(nvarchar(400), s.[CuentaBancaria]) COLLATE Latin1_General_100_BIN2)) AS x (v)
      WHERE x.v <> N'') AS d
WHERE NOT EXISTS (SELECT 1 FROM osdy_anon.number AS m WHERE m.original = d.v);
```

Money is converted with style 2. `CONVERT` cuts without a word, so a column whose real longest value passes 400 characters (64 for numbers) doesn't take these rules: it goes back to undecided.

### What counts as the same value

| Case | What happens |
| --- | --- |
| `NULL`, empty, only spaces | Stay as they are. They aren't a person's, and `NULL` has a meaning |
| Trailing spaces, `char(20)` and `varchar(20)` | The same: `=` ignores them, `BIN2` included [E3] |
| `0801-1985-02341` and `0801198502341` | The same number: `canon` has only letters and digits. Each keeps its own separators |
| varchar `'001'` and int `1` | The same number: leading zeros go out of `canon` and are put back. The first digit drawn is never 0. So `'001'` → `'007'` and `1` → `7`, and a join by either still works |
| `ana@x.hn` and `ANA@X.HN` | The same where the collation says so |
| Two collations in one kind | `canon` uses the least sensitive of its columns' (`COLLATIONPROPERTY(…, 'ComparisonStyle')`). Columns tied by a foreign key always have the same one [K] |
| A unique column that tells `ABC` from `abc` | Letters keep their case, so numbers stay unique. For the other kinds the uniqueness check below finds it |

There is **one list per kind for the whole database**, not per table. So columns related without a foreign key match if they have the same rule, and the screen offers the same rule to columns with the same name.

**Not kept:** a relation *between* values. An RTN that has the identity number inside no longer has it. `NombreCompleto` doesn't match `Nombre` + `Apellido` elsewhere. An email doesn't match its person's name. The screen says it.

### Rule: number with the same format

`pattern` is `canon` with `9` for digits and `A` for letters. Full code, and its cost, in experiment 2 [E2]; that each row gets its own random bytes, in experiment 1 [E1].

1. `canon`, `zeros` and `pattern`, by characters.
2. Per pattern, the space is `S = 9 · 10^(d−1)` if all are digits, and `26^letters · 10^digits` otherwise, or what fits under `cap`. `u` is how many different ones there are.
3. **If `4u ≤ S`**, draw. Each round draws for those that lack one and throws away those that equal a real number, another drawn one, or pass `cap`. At least half of the draws are good, so 60 rounds are more than enough. If any is left, the run stops here, before the new database.
4. **If `4u > S`** there aren't enough numbers, as with codes of 3 digits. The same codes are **dealt**: in a random order, each takes the next one's. They stay unique and in format, and none keeps its own. But they are codes that exist, so for these the app **can't** say that no original is left. The detail and Review say how many.
5. Put back zeros, separators and the case of letters.

An `int` of 10 digits can't pass 2,147,483,647: for a capped number as long as its cap, the first digit is drawn from 1 to the cap's first.

- Any integer, `decimal`, `money` or text column can take it. In an amount the sign, the point and the count of digits stay, so the **order of magnitude stays**: a salary of 31,750 is still of five figures. Said in the detail. `float` and `real` don't take it.
- Letters outside A–Z (`Ñ`) stay. A value with nothing to change, or with control characters, returns its column to undecided.
- **Check digits aren't valid** (cards, IBAN, national documents with one), nor are the year or the town inside an identity number. An application that validates them will refuse them. The person asked for the format, not the algorithm. In exchange nearly none is someone's real number.

### Rule: phone with the same format

As numbers, in its own list, with two differences:

- A known country code after `+` (`502` to `507`, `1`, `52`, `34`) stays and isn't in `canon`, so `+504 9987-1204` and `9987-1204` are the same phone.
- [D, **to be confirmed by the user**] The first digit of the rest becomes `0` (`1` if some column of the kind is numeric). An invented phone can be a stranger's, and a test application sends messages. No national number in the region starts with 0. The cost: an application that checks the first digit refuses it.

### Rule: invented email

```sql
SELECT w.text + N'.' + CONVERT(nvarchar(20), 1000 + c.r) + N'@correo.invalid'
```

`r` is the place in a random order, so it never repeats. `.invalid` is reserved and never resolves (RFC 2606) [K]. The word is a name without accents. In a column shorter than 32 characters the word is `u`; with less than 24 the rule isn't offered. Everything that isn't empty changes, `N/A` included.

### Rule: invented name

`word` has Spanish words of Honduras and Central America, written for this and checked by a person: 120 given names, 150 surnames, 30 openings and 200 words for companies.

- Column kinds: whole name, given name (`Nombre` in a table that also has `Apellido`, `PrimerNombre`), surname, company. Each has its list.
- Whole: given name and two surnames (2.7 M), with two given names when `4u > S` (324 M). Two bytes of `seed` choose each word. It is drawn in rounds like numbers, so it never equals a whole real name and never repeats.
- Given names and surnames alone repeat and coincide with others' real ones: there is no other way. Only the value's own is avoided, and they always have `how = 1`.
- **Gender isn't guessed.** A woman may be called Óscar. Guessing would fail often and would say something about the real person.
- Room: 34 characters for the whole form, 22 for one surname, 10 for a given name alone. Under 10 it isn't offered. `core` tests that no form of any word passes its room.

### Rule: invented address

`Col. Los Almendros, 7.ª calle, 12 avenida, casa 4410`: 80 invented places, street 1 to 30, avenue 1 to 25, house 1 to 9999. In rounds, so it never equals a real one of the database. In less than 52 characters, `Col. Los Almendros, casa 4410`; in less than 30, not offered. It **doesn't keep the city**: another column may still have the real one, as the limits say.

### Rule: shifted date

[D] The shift is **per day**, equal in all tables: a `day (original date PRIMARY KEY, shift smallint)`, with a random shift from −180 to 180, never 0.

```sql
DATEADD(day, d.shift, s.[FechaNacimiento])   -- the time of the day stays
```

- The same birth date gives the same one everywhere.
- A past day never goes to the future: the shift changes sign. Nor out of the type: `smalldatetime` and `datetime` have their own start.
- Days that mean "none" stay: 1753-01-01, 1900-01-01, 9999-12-31 and the type's first and last.
- Rejected: one shift for the whole run (one known birth date undoes all), and one per person (which columns make a person isn't known).
- **Not kept:** the distance between two dates of a row. The detail of a column warns if its table has another one with the rule. Someone may turn 17. And it's still near: the year and the age can almost be guessed. Said in the detail.

### Fixed text, empty, as is

- **Fixed text:** only text columns, not in a unique index by itself, no longer than the column.
- **Vaciar:** `NULL`; `N''` or `0x` if it doesn't take `NULL`. Not offered for other `NOT NULL` types.
- **Dejar:** the value itself.

### The `INSERT`

It runs with the temporary (or the snapshot) as the current database, so no Query Store of the new one has its text.

```sql
SET IDENTITY_INSERT [ventas_anonima].[dbo].[Clientes] ON;
INSERT INTO [ventas_anonima].[dbo].[Clientes] WITH (TABLOCK)
       ([Id], [RTN], [Nombre], [FechaNacimiento], [Notas])
SELECT s.[Id],
       CASE WHEN s.[RTN] IS NULL OR s.[RTN] = '' THEN s.[RTN] ELSE m1.fresh END,
       CASE WHEN s.[Nombre] IS NULL OR s.[Nombre] = N'' THEN s.[Nombre] ELSE m2.fresh END,
       DATEADD(day, m3.shift, s.[FechaNacimiento]),
       NULL
FROM [dbo].[Clientes] AS s
LEFT JOIN [temporal].osdy_anon.number AS m1
       ON m1.original = CONVERT(nvarchar(400), s.[RTN]) COLLATE Latin1_General_100_BIN2
LEFT JOIN [temporal].osdy_anon.name AS m2
       ON m2.original = CONVERT(nvarchar(400), s.[Nombre]) COLLATE Latin1_General_100_BIN2
LEFT JOIN [temporal].osdy_anon.day AS m3 ON m3.original = CONVERT(date, s.[FechaNacimiento]);
SET IDENTITY_INSERT [ventas_anonima].[dbo].[Clientes] OFF;
```

- **If a value isn't in the list, the result is `NULL`, never the real value.** The check counts it. That's why it isn't `COALESCE(m1.fresh, s.[RTN])`.
- Nothing wraps `fresh` in a `CONVERT` to text: it would cut in silence. Assigning it fails instead. Number types do have `CONVERT`, and no comparison with `''`.
- The list of columns always has all of them: a column without a decision is an error of the app, not a column left out.

`core` writes this `SELECT` once per table, the **projection**, with each output column under its own name. The checks before filling use it too.

### What can fail, found in Prepare

Over the projection `p`, before the new database exists [E12]:

```sql
-- Each unique index or constraint with a changed column; `filter` as the index has it
SELECT COUNT_BIG(*) FROM (SELECT 1 AS x FROM (<projection>) AS p
                          WHERE <filter> GROUP BY p.[A], p.[B] HAVING COUNT_BIG(*) > 1) AS r;
-- Each check with a changed column
SELECT COUNT_BIG(*) FROM (<projection>) AS p WHERE NOT (<definition>);
```

- Composite unique indexes need nothing else: numbers, phones, emails, whole names and addresses give different results to different values, so a repeated pair can only come from dates, short forms, collations, or something emptied. This query finds them, and the column goes back to undecided: "se repetiría en 12 filas de `UQ_…`".
- A filter that compares a changed column with a literal covers other rows afterwards, and the literal may be a real value: it is listed.
- **A check the invented values break doesn't block:** it is created `WITH NOCHECK`, as the generator does with untrusted ones, and listed with its count of rows. Blocking would leave the person without a rule to choose, and nothing leaks. Later changes to those rows will fail.
- Longest values: measured in the same pass.

---

## 3. Classification

Pure, in `core`, from names and a sample. `TABLESAMPLE (5000 ROWS)` with `TOP (1000)`, and the first 1,000 if that gives fewer: only the first rows would be the oldest ones, often tests. Each text is cut at 200 characters. The sample stays in memory; after classifying, only three values per column are kept to show them, until the wizard closes.

**By name.** Without accents, split by `_`, case changes and digits, and without `tbl`, `col`, `str`, `txt`, `vc`, `c`, `fld`.

| Kind | Words | Ambiguous: only with the sample |
| --- | --- | --- |
| Person | nombre, apellido, titular, beneficiario, cliente, contacto, fullname, firstname, lastname, surname, holder | nom, ape, name, firma |
| Company | razonsocial, empresa, company | proveedor |
| Email | correo, email, mail | |
| Phone | telefono, tel, celular, cel, movil, phone, mobile, fax, whatsapp | |
| Number | identidad, dni, rtn, cedula, pasaporte, licencia, nit, nss, ssn, cuenta, cta, iban, tarjeta, card, placa, poliza | ced, id, ident, pan |
| Address | direccion, domicilio, address, calle, colonia, barrio | dir, addr |
| IP (Vaciar is proposed) | direccionip, ipaddress | ip |
| Birth | nacimiento, birth, dob, birthday | nac |
| Others, undecided | salario, sueldo, latitud, longitud, foto, huella, clave, password, token, diagnostico, religion | |

**By sample.** `f` is the share of non-empty values with the shape. Strong shapes: email, IP, IBAN, card (Luhn), Honduran identity or RTN. Weak ones: 8 digits as a phone, a first word from the list of names, `Col.`/`Bo.`/`Res.` or street and number.

| Name | Sample | Result |
| --- | --- | --- |
| Yes | `f ≥ 0.8` | Proposed rule |
| Yes | less, or fewer than 20 values | Undecided: "¿Nombre?" |
| No | strong, `f ≥ 0.8` | Proposed rule |
| No | strong, any value under that | Undecided: mixed |
| No | weak, `f ≥ 0.3` | Undecided |
| No | none | Stays as is |

**Always undecided**, whatever its name: free text (`max`, over 255 declared, or a fifth of the sample with 4 words or more), XML, JSON (starts with `{` or `[`), binary, `sql_variant`, `hierarchyid`, `geography` and `geometry`, CLR types, names from "Others", and text with no value in the sample but some in the table. A column that is empty **in the whole table**, asked to the server, stays as is.

Reviewable with thousands of columns:

- Foreign keys aren't decided apart. Columns tied by them make a group (also in chains, cycles, composite keys and to themselves), with one rule, shown on the referenced one. In a group, a rule one member can't take isn't offered.
- A choice is offered to the others with the same name and kind, as drawn.
- Undecided ones can be given a rule in bulk, but not confirmed in bulk without one.
- "Quedan igual" shows texts first, then whole numbers of 7 to 14 digits, then the rest: what could be wrong is on top.
- **Nothing starts** with an undecided column or a group without confirmation. `core` refuses to write the script; it isn't only a disabled button.

---

## 4. Looking for real values

### Before creating anything: the columns that stay as they are

`INSERT … SELECT` copies these columns as they are, so looking in the source is the same as looking in the result, in time to decide. All text columns that stay, and integers of 7 digits or more:

1. **The whole cell** equals a real value from the lists (phones, emails, whole names, and numbers of 6 characters or more). Hash join, all rows.
2. **Something with the shape of an email** inside, all rows: `LIKE N'%_@_%._%'`.
3. **Real names inside a text:** the first 400 characters split in words, and each pair of adjacent words (3 letters or more) compared with the pairs of the real names. All rows up to 1 million per table, a sample of 1 million above. [E12]
4. **Phones and numbers inside a text** of several words: 8 digits or more once `-` and spaces are out. Same limit.

Anything found returns the column to undecided with its count: "12 filas tienen el nombre o el correo de un cliente". The person can still leave it: false alarms exist (`San José`).

The literals of modules, defaults, checks, filters and computed definitions, taken with `tokens.rs`, are compared with the lists too. Those found are listed with the module's name, not changed.

### At the end, in the new database

| Check | How | Cost |
| --- | --- | --- |
| Rows | `COUNT_BIG(*)` of each table on both sides | One scan each |
| Nothing lost | `COUNT_BIG(column)` of each changed column on both sides, except emptied ones | The same scan |
| No original left | Each changed column joined with the originals of its kind where `how = 0`: must be 0 rows. All rows | One hash join per column |
| Only invented | Each value that isn't empty is in `fresh` of its kind. All rows, also for given names, dealt codes and dates | The same |
| Foreign keys | Created `WITH CHECK`: the server read them. The ones untrusted in the source are counted apart | Part of step 8 |

If one fails, the new database **isn't ready**: it stays closed to others, the screen says what was found and offers to drop it. That would be an error of the app, not a decision for the person.

### What it proves

| It proves | It doesn't |
| --- | --- |
| In the columns with a rule, no cell equals one of the real values it replaced (but for dealt codes, and given names, surnames and dates, which coincide) | That a column left as is has nothing personal |
| Every table has all of its rows, and every key points to something | That nobody can be recognized by amounts, dates, city or how many invoices they have |
| In the columns left as is, whole values and emails weren't found | Names written in another way, nicknames, initials, what is inside images, and texts beyond what was looked at |

Words for the result: "En las 92 columnas cambiadas no se encontró ningún valor original." For the rest: "Se buscaron nombres, correos, teléfonos y números conocidos en las 2.394 que quedaron igual", with what was sampled. Never "no hay datos reales", nor "anónima" as a legal guarantee: for the law it is likely **pseudonymized** data.

### Real data elsewhere

| Where | What we do | What is left |
| --- | --- | --- |
| Statistics, Query Store, plan cache | Statistics aren't copied. In our statements there are no real values: they are only names of columns [E11] | The plan cache keeps the structure |
| `tempdb` | No real value is saved there by us | Sorts, joins and spills do write some. Its pages are reused and its files made again on restart, without wiping. Said in the report |
| The files of the temporary ones | `DROP DATABASE` deletes them | The disk's sectors aren't wiped. Nor are the server's own backups or the machine's, if one ran meanwhile |
| Log of the new one | Never had a real value, but for the columns left as is | |
| `msdb` | Nothing | The restore's history: names and paths, no data |
| The `.bak` | Reminded with its path, as drawn | It still has everything |
| Error messages | 2601, 2627, 2628, 245 and 8114 quote values [K] [E8]. The server's words are only on the screen. The app's log and the report get number, table and step | |
| App: history, library, assistant, phones | The wizard writes nothing in them and isn't on the phones. "Abrir en el editor" sends the script, which has no data but the fixed texts; the assistant can read it, as any script | |
| The server's audits, Extended Events, replicas | Nothing | What the server's administrator has on |

---

## 5. Not losing or harming anything

**Creating.** `RESTORE` **never** has `REPLACE`, and every file goes to a new name with the random suffix (`move_files`). `CREATE DATABASE` fails if the name exists (1801), or its files do (5170) [K]. Checking names before is a courtesy to the person; the protection is the server's. The app only considers its own a database whose creation it saw succeed.

```sql
RESTORE DATABASE [ventas_datos_reales_7f3a91c2] FROM DISK = N'…'
WITH FILE = 1, MOVE …, RESTRICTED_USER, STATS = 5;
```

`RESTRICTED_USER` goes in the restore itself: there is no moment when it's open. It lets in `sysadmin`, `dbcreator` **and the copy's own `db_owner` members**, who may have a login with the same SID here [K]. So the screen says "administradores y dueños de la base", not "solo administradores".

**Right after**, in this order: `READ_WRITE` if it came read-only, `RECOVERY SIMPLE`, the server's compatibility level, `DISABLE TRIGGER ALL ON DATABASE` (production's triggers would fire with what we create) [E5], security policies off, the mark:

```sql
EXEC [ventas_datos_reales_7f3a91c2].sys.sp_addextendedproperty
     @name = N'osdy.anonymize', @value = N'<run>';
```

The app reads back `database_id` and `create_date` and saves them.

**The local record**, one file in the app's data folder written **before** the restore: run, server and login, both names, step, `create_date` once known. No column nor value. It goes when nothing is left.

**Proof before every `DROP`.** In the same batch as the `DROP`, by the server:

```sql
USE [master];
DECLARE @found nvarchar(36);
IF DATABASEPROPERTYEX(N'ventas_datos_reales_7f3a91c2', N'Status') = N'ONLINE'
    EXEC [ventas_datos_reales_7f3a91c2].sys.sp_executesql
         N'SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
           WHERE class = 0 AND name = N''osdy.anonymize''',
         N'@found nvarchar(36) OUTPUT', @found OUTPUT;
IF @found IS NULL OR @found <> N'<run>' OR NOT EXISTS (
    SELECT 1 FROM sys.databases WHERE name = N'ventas_datos_reales_7f3a91c2'
      AND CONVERT(nvarchar(30), create_date, 126) = N'<created>')
BEGIN
    RAISERROR(N'This is not the database this run made: nothing was dropped.', 16, 1);
    RETURN;
END;
ALTER DATABASE [ventas_datos_reales_7f3a91c2] SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
DROP DATABASE [ventas_datos_reales_7f3a91c2];
```

- The random mark is the proof. Name and date are a second one. `database_guid` and the recovery fork were rejected: they come from the backup, or change for reasons of their own, and prove nothing that the mark doesn't [E4].
- A snapshot can't have a mark. Its proof: `source_database_id` is the source's, plus name and date. Dropping it never touches the source [K].
- Without proof (left `RESTORING`, without mark, or from another computer) the app **doesn't drop by itself**: it shows name, date and size, and asks to type the name, as Restore does.
- After it, `DB_ID` must be `NULL`. If not, the end isn't "Lista": "la copia con los datos reales sigue en el servidor", in red, with **Borrar**.
- It is dropped online: dropping an offline database leaves its files [K].

**Space.** Asked before each step, with `sys.dm_os_volume_stats`:

| Before | Needed |
| --- | --- |
| Restoring | Sum of `Size` in `FILELISTONLY`, logs included. The server checks it too (3257) [K] |
| Preparing | Twice the text of the distinct values, as estimated from the sample |
| Creating | Used pages of the copied tables + 1.2 × the largest index + 10% |

If the volume can't be read (permission, or no database there yet), it says so and lets it go on. During the filling, under 5% or 2 GB free, it stops before the next table.

**When it is cut**

| What | What stays | What the app does |
| --- | --- | --- |
| **Detener** | The `INSERT` in course is undone by the server | Asks, as drawn. By default drops both |
| A table fails | Both databases | The "Falló a medias" screen. Retrying drops the new one (proved) and fills again from the first table, with the same decisions and lists |
| Lost connection | The server undoes what ran; a half restore stays `RESTORING` | Connects once more, to see and say what there is |
| Closing the app | | Asks first: keep working, or stop and drop |
| The app or this computer dies | The databases. **Nobody drops them until the app returns** | On the next connection to that server, the local record. It asks the server and offers "Quedó una copia con datos reales del 30/12" with **Borrar** |
| Another computer | | The explorer shows an alert icon on names with `_datos_reales_` or `_foto_real_` and 8 hex digits |

Rejected: a SQL Agent job that drops it later. It's something installed, Express has no Agent, and it would drop a database without anyone looking.

**The new one while filling** has the same mark and `RESTRICTED_USER`: nobody takes an unfinished one for ready. Passing the check opens it (`MULTI_USER`) and removes the mark.

**Production.** The mark of the connection asks for the box as drawn. For a live database in production it adds that the snapshot makes each page's first change slower while it exists.

**A live source** is read from a database snapshot: all tables at the same moment, without version store or locks, and nothing is written in the source. Every edition has it from 2016 SP1, before that Enterprise [K] [E14]. If the server refuses (edition, memory-optimized filegroup), it says to use a `.bak` instead. Rejected: `SNAPSHOT` isolation (one transaction of hours, and it has to be on in the source), reading table by table without it (customers and invoices of different moments), and taking a backup by ourselves (another file with real data). If a security policy filters rows in the source, it refuses: rows would be missing. In a restored copy it turns it off.

**Permissions.** `dbcreator` should be enough to restore, create and drop, the login being the owner of both [E9]. `sysadmin` isn't asked for. `VIEW SERVER STATE` only adds progress and space.

---

## 6. Size, time, progress

- One transaction per table. With `SIMPLE`, `TABLOCK` and an empty table it is minimally logged; documented for heaps, and from practice for an empty clustered index [E6]. In batches the second would already be fully logged, and there would be half tables to understand. The price: cancelling a large table takes as long as undoing it.
- The log of the new one grows with its largest index, not with the whole.
- Two connections: one works, the other asks. Progress of the restore as today (`progress_query`). Of a table, its rows or pages so far in `sys.dm_db_partition_stats` [E7]; if it doesn't say, only the finished tables and the time. Remaining time appears after 5% of the rows, from the real speed.
- Tables go from smallest to largest, so an error of structure shows early. Columns with the longest lists decide the cost: about 1 KB per distinct value, at most.
- Not measured: the test server only takes databases of 8 MB. Expected: up to 50 GB and 50 million rows within an hour or two. Above 100 GB, or 20 million distinct values in a kind, it warns and lets it go on. The first real use is the real measure.
- A statement isn't limited in time. The driver gives up after 10,000 statements without an answer in a batch: the rounds are a few hundred [K].

---

## What the screens have to change

The drawing was approved; these differences come from the above and need the person's yes.

1. **The search of originals in what stays as is goes before Review**, with its progress. In the drawing it was at the end, with **Vaciar la columna** there. By then the new database has those values in its files and log, and an `UPDATE` doesn't take them out (section 1). In "Listo" there is no longer anything to review.
2. The script says "tabla de equivalencias", not "la clave": there is no key and no `[anon]` functions. In "Falló a medias", the reason to start from the first table changes too: a half-filled database can't be proved right.
3. From a live database: "Se lee de una foto de este momento, que se borra al terminar", instead of "Hazlo cuando nadie la esté cambiando". Two temporary ones then.
4. "Administradores y dueños de la base" for who can open the copy.
5. "Dirección reservada" → an invented address.
6. "No se copia" has more lines, and tables that don't come are said already in Columns.

What it must always say: the three limits already drawn (people recognized by amounts, dates or city; modules as they are; columns left as is), and:

- Mientras exista, la copia temporal tiene los datos reales. Si la app se cierra de golpe, queda en el servidor.
- Los números inventados no pasan una validación de dígito verificador.
- Las fechas quedan cerca de las reales: la edad casi no cambia.
- El disco y `tempdb` no se borran a fondo.
- La copia de seguridad sigue teniendo todo.

## 7. Building it

Each is a commit with its tests. Nothing of 5 onward without the experiments answered.

1. **`table_script`, `dump`:** clustered apart, other keys and indexes after, the data step. Tests: today's scripts don't change; the order with a foreign key cycle; each thing of section 1's table is listed.
2. **`anonymize/classify`:** names, shapes, thresholds, groups by foreign key. Tests: a case per row of the tables of section 3; abbreviations; chains, cycles, composites; always undecided.
3. **`anonymize/words`, `anonymize/rules`:** lists and the SQL of each kind. Tests: no form passes its room; no repeated words; which rule each type takes, with unique and `NOT NULL`.
4. **`anonymize/script`:** lists, projection, checks before, filling, check after. Tests: it refuses with an undecided column; every column appears; none has the real value as its alternative; names with `]` and `'`; 2012's syntax only (no `STRING_AGG`, `TRANSLATE`, `SESSION_CONTEXT`, `DROP … IF EXISTS`).
5. **`anonymize/run`:** the steps as a machine like `Dump`, the local record, mark, proof and `DROP`, cleaning after each cut. Tests: each cut gives its steps; without proof there is no `DROP`; `REPLACE` is never there.
6. **Real server, `real_anonymize` (`--ignored`), before the screens:** a database of 8 MB with a mark in every text column and a table of each kind. It runs all, backs up the result without compression and looks for the marks **in the bytes of the `.bak`** in both encodings, as experiment 10. It also cuts the run at each step and looks at what is left. An independent reviewer runs it.
7. **Screens 1 and 2**, with the restore and the sample.
8. **Screens 3 to 5**, with failure, cancel, report.
9. **What was left behind:** on connecting, explorer, closing the app.
10. **A live source**, with its snapshot.
11. Documents: `architecture.md`, `integrations.md`, `security.md`, `README.md`, and the release notes.

---

## Experiments

On SQL Server 2022, with databases of 8 MB. `<DATA>` and `<BACKUP>` are the server's folders with their final separator:

```sql
SELECT SERVERPROPERTY('InstanceDefaultDataPath'), SERVERPROPERTY('InstanceDefaultBackupPath');
```

Every name starts with `osdy_e_`. If one already exists, stop: the script must not be changed to replace it. Run them in order; each says what is expected.

### Setup

```sql
CREATE DATABASE osdy_e_src;
GO
ALTER DATABASE osdy_e_src SET RECOVERY SIMPLE;
GO
USE osdy_e_src;
GO
CREATE SCHEMA osdy_anon;
GO
CREATE TABLE osdy_anon.n (i int NOT NULL PRIMARY KEY);
INSERT osdy_anon.n SELECT TOP (400) ROW_NUMBER() OVER (ORDER BY (SELECT 1)) FROM sys.all_columns;
CREATE TABLE dbo.Clientes (
    Id int IDENTITY(1, 1) NOT NULL CONSTRAINT PK_Clientes PRIMARY KEY,
    RTN varchar(20) NOT NULL CONSTRAINT UQ_RTN UNIQUE,
    Nombre nvarchar(120) NOT NULL, Notas nvarchar(200) NULL,
    Version rowversion, Clave AS (UPPER(RTN)) PERSISTED);
INSERT dbo.Clientes (RTN, Nombre, Notas)
SELECT TOP (5000) '0801-1985-' + RIGHT('0000' + CONVERT(varchar(5), ROW_NUMBER() OVER (ORDER BY (SELECT 1))), 5),
       N'OSDYMARCA Mejía', N'Llamar a OSDYMARCA'
FROM sys.all_columns AS a CROSS JOIN sys.all_columns AS b;
```

### 1. Is the random value different in each row?

```sql
USE osdy_e_src;
SELECT TOP (20000) CONVERT(varbinary(64), NULL) AS seed INTO dbo.e1
FROM sys.all_columns AS a CROSS JOIN sys.all_columns AS b;
UPDATE dbo.e1 SET seed = CRYPT_GEN_RANDOM(64);
SELECT COUNT(*) AS rows_, COUNT(DISTINCT seed) AS seeds FROM dbo.e1;
DROP TABLE dbo.e1;
```

Expected: 20000 and 20000.

### 2. Numbers with the same format, whole

```sql
USE osdy_e_src;
GO
CREATE TABLE osdy_anon.number (
    original nvarchar(400) COLLATE Latin1_General_100_BIN2 NOT NULL PRIMARY KEY,
    canon varchar(64) COLLATE Latin1_General_100_BIN2 NULL, zeros int NULL, how tinyint NULL,
    fresh nvarchar(400) COLLATE Latin1_General_100_BIN2 NULL);
CREATE TABLE osdy_anon.number_canon (
    canon varchar(64) COLLATE Latin1_General_100_BIN2 NOT NULL PRIMARY KEY,
    pattern varchar(64) COLLATE Latin1_General_100_BIN2 NULL, seed binary(64) NULL,
    round int NULL, how tinyint NOT NULL DEFAULT 0,
    fresh varchar(64) COLLATE Latin1_General_100_BIN2 NULL);
GO
SET STATISTICS TIME ON;
INSERT osdy_anon.number (original)
SELECT DISTINCT CONVERT(nvarchar(400), RTN) COLLATE Latin1_General_100_BIN2 FROM dbo.Clientes
UNION SELECT v FROM (VALUES (N'0801-1985-99999'), (N'0801198599999'), (N'801198599999'), (N'001'), (N'1'),
    (N'000'), (N'HAB 4821'), (N'hab4821'), (N'a&b<9 7>'), (N'Ñ-12345'), (N'-31750.00'),
    (N'1234567890123456789012345678901234567890')) AS x (v);
INSERT osdy_anon.number (original) VALUES (N'2'), (N'3'), (N'4');

UPDATE m SET canon = UPPER(COALESCE(x.text, N''))
FROM osdy_anon.number AS m
CROSS APPLY (SELECT SUBSTRING(m.original, n.i, 1) AS [text()] FROM osdy_anon.n AS n
             WHERE n.i <= LEN(m.original) AND SUBSTRING(m.original, n.i, 1) LIKE N'[0-9A-Za-z]'
             ORDER BY n.i FOR XML PATH('')) AS x (text);
UPDATE osdy_anon.number SET zeros =
    CASE WHEN canon LIKE '%[^0-9]%' THEN 0 ELSE PATINDEX('%[^0]%', canon + 'x') - 1 END;
UPDATE osdy_anon.number SET canon = SUBSTRING(canon, zeros + 1, 64);
UPDATE osdy_anon.number SET how = 2, fresh = original WHERE canon = '';

INSERT osdy_anon.number_canon (canon, pattern, seed)
SELECT d.canon, x.text, CRYPT_GEN_RANDOM(64)
FROM (SELECT DISTINCT canon FROM osdy_anon.number WHERE canon <> '') AS d
CROSS APPLY (SELECT CASE WHEN SUBSTRING(d.canon, n.i, 1) LIKE '[0-9]' THEN '9' ELSE 'A' END AS [text()]
             FROM osdy_anon.n AS n WHERE n.i <= LEN(d.canon) ORDER BY n.i FOR XML PATH('')) AS x (text);

WITH k AS (SELECT pattern, COUNT_BIG(*) AS used, LEN(pattern) AS size,
                  LEN(pattern) - LEN(REPLACE(pattern, 'A', '')) AS letters
           FROM osdy_anon.number_canon GROUP BY pattern)
UPDATE c SET how = 1
FROM osdy_anon.number_canon AS c JOIN k ON k.pattern = c.pattern
WHERE 4.0 * k.used > CASE WHEN k.letters = 0 THEN 9 * POWER(CONVERT(float, 10), k.size - 1)
    ELSE POWER(CONVERT(float, 26), k.letters) * POWER(CONVERT(float, 10), k.size - k.letters) END;

DECLARE @round int = 0;
WHILE @round < 60 AND EXISTS (SELECT 1 FROM osdy_anon.number_canon WHERE how = 0 AND fresh IS NULL)
BEGIN
    SET @round += 1;
    UPDATE osdy_anon.number_canon SET seed = CRYPT_GEN_RANDOM(64), round = @round
    WHERE how = 0 AND fresh IS NULL;
    UPDATE c SET fresh = x.text
    FROM osdy_anon.number_canon AS c
    CROSS APPLY (SELECT CASE
            WHEN SUBSTRING(c.pattern, n.i, 1) = 'A' THEN CHAR(65 + CONVERT(int, SUBSTRING(c.seed, n.i, 1)) % 26)
            WHEN n.i = 1 AND c.pattern NOT LIKE '%A%' THEN CHAR(49 + CONVERT(int, SUBSTRING(c.seed, n.i, 1)) % 9)
            ELSE CHAR(48 + CONVERT(int, SUBSTRING(c.seed, n.i, 1)) % 10) END AS [text()]
        FROM osdy_anon.n AS n WHERE n.i <= LEN(c.pattern) ORDER BY n.i FOR XML PATH('')) AS x (text)
    WHERE c.how = 0 AND c.round = @round;
    UPDATE c SET fresh = NULL
    FROM osdy_anon.number_canon AS c
    WHERE c.how = 0 AND c.round = @round
      AND (EXISTS (SELECT 1 FROM osdy_anon.number_canon AS r WHERE r.canon = c.fresh)
        OR EXISTS (SELECT 1 FROM osdy_anon.number_canon AS o WHERE o.how = 0 AND o.fresh = c.fresh
                   AND (o.round < c.round OR (o.round = c.round AND o.canon < c.canon))));
END;
SELECT @round AS rounds;

WITH o AS (SELECT canon, pattern, ROW_NUMBER() OVER (PARTITION BY pattern ORDER BY seed, canon) AS r,
                  COUNT(*) OVER (PARTITION BY pattern) AS u
           FROM osdy_anon.number_canon WHERE how = 1)
UPDATE c SET fresh = b.canon
FROM osdy_anon.number_canon AS c JOIN o AS a ON a.canon = c.canon
JOIN o AS b ON b.pattern = a.pattern AND b.r = a.r % a.u + 1;

UPDATE m SET how = c.how, fresh = x.v.value('.', 'nvarchar(400)')
FROM osdy_anon.number AS m JOIN osdy_anon.number_canon AS c ON c.canon = m.canon
CROSS APPLY (SELECT CASE
        WHEN q.ch NOT LIKE N'[0-9A-Za-z]' THEN q.ch
        WHEN q.k <= m.zeros THEN N'0'
        WHEN q.ch LIKE N'[a-z]' THEN LOWER(SUBSTRING(c.fresh, q.k - m.zeros, 1))
        ELSE SUBSTRING(c.fresh, q.k - m.zeros, 1) END AS [text()]
    FROM (SELECT n.i, SUBSTRING(m.original, n.i, 1) AS ch,
                 SUM(CASE WHEN SUBSTRING(m.original, n.i, 1) LIKE N'[0-9A-Za-z]' THEN 1 ELSE 0 END)
                     OVER (ORDER BY n.i ROWS UNBOUNDED PRECEDING) AS k
          FROM osdy_anon.n AS n WHERE n.i <= LEN(m.original)) AS q
    ORDER BY q.i FOR XML PATH(''), TYPE) AS x (v);
SET STATISTICS TIME OFF;

SELECT original, fresh, canon, zeros, how FROM osdy_anon.number WHERE original NOT LIKE N'0801-1985-0%';
SELECT COUNT(*) AS all_, COUNT(fresh) AS with_fresh, COUNT(DISTINCT fresh) AS different,
       SUM(CASE WHEN LEN(fresh) <> LEN(original) THEN 1 ELSE 0 END) AS other_length,
       SUM(CASE WHEN fresh = original AND how <> 2 THEN 1 ELSE 0 END) AS the_same,
       SUM(CASE WHEN how = 0 AND EXISTS (SELECT 1 FROM osdy_anon.number AS r WHERE r.original = m.fresh)
           THEN 1 ELSE 0 END) AS real_ones
FROM osdy_anon.number AS m;
```

Expected: the first three rows with the same digits (zero and dashes apart); `001` ends in the digit of `1`; `1` to `4` are dealt (`how` 1); `HAB 4821` and `hab4821` with the same letters and digits, each in its form; `a&b<9 7>` with its signs and space; `000` the same. In the totals, the first three equal and the last three 0. Note the times and the rounds: they are the only measure of cost we'll have.

### 3. Same value: spaces, zeros, conversions

```sql
USE osdy_e_src;
SELECT CASE WHEN N'a' COLLATE Latin1_General_100_BIN2 = N'a  ' THEN 1 ELSE 0 END AS pads,
       CASE WHEN N'   ' = N'' THEN 1 ELSE 0 END AS blank_is_empty,
       CASE WHEN '001' = 1 THEN 1 ELSE 0 END AS zeros_equal,
       (SELECT COUNT(*) FROM (SELECT DISTINCT v COLLATE Latin1_General_100_BIN2 AS v
            FROM (VALUES (N'a'), (N'a '), (N'A')) AS x (v)) AS d) AS different,
       COLLATIONPROPERTY('Modern_Spanish_CI_AS', 'ComparisonStyle') AS ci_as,
       COLLATIONPROPERTY('Modern_Spanish_CS_AS', 'ComparisonStyle') AS cs_as;
CREATE TABLE dbo.e3 (a int NULL, b money NULL, c decimal(12, 2) NULL, d varchar(5) NULL);
INSERT dbo.e3 (a, b, c) SELECT CONVERT(int, v), CONVERT(money, v), CONVERT(decimal(12, 2), v) FROM (SELECT N'7412' AS v) AS x;
INSERT dbo.e3 (d) SELECT v FROM (SELECT CONVERT(nvarchar(400), N'123456') AS v) AS x;
SELECT * FROM dbo.e3;
DROP TABLE dbo.e3;
```

Expected: 1, 1, 1, 2; `ci_as` with the bit 1 and `cs_as` without it; the second `INSERT` **fails** (2628) instead of cutting.

### 4. What identifies a restored copy

```sql
BACKUP DATABASE osdy_e_src TO DISK = N'<BACKUP>osdy_e_src.bak' WITH COPY_ONLY, NO_COMPRESSION, INIT;
GO
RESTORE DATABASE osdy_e_tmp FROM DISK = N'<BACKUP>osdy_e_src.bak'
WITH MOVE N'osdy_e_src' TO N'<DATA>osdy_e_tmp.mdf', MOVE N'osdy_e_src_log' TO N'<DATA>osdy_e_tmp_log.ldf',
     RESTRICTED_USER;
GO
EXEC osdy_e_tmp.sys.sp_addextendedproperty @name = N'osdy.anonymize', @value = N'run-1';
SELECT d.name, d.database_id, CONVERT(nvarchar(30), d.create_date, 126) AS created, d.user_access_desc,
       d.is_broker_enabled, d.is_trustworthy_on, SUSER_SNAME(d.owner_sid) AS owner_, r.database_guid, r.recovery_fork_guid, r.family_guid
FROM sys.databases AS d JOIN sys.database_recovery_status AS r ON r.database_id = d.database_id
WHERE d.name LIKE N'osdy[_]e[_]%';
GO
RESTORE DATABASE osdy_e_tmp FROM DISK = N'<BACKUP>osdy_e_src.bak'
WITH MOVE N'osdy_e_src' TO N'<DATA>osdy_e_tmp.mdf', MOVE N'osdy_e_src_log' TO N'<DATA>osdy_e_tmp_log.ldf';
GO
CREATE DATABASE osdy_e_tmp;
```

Expected: the copy's `create_date` is the restore's, not the source's; `RESTRICTED_USER`, broker and trustworthy off; the last two fail without touching it. Then run section 5's `DROP` batch with this name **and a wrong `run`**: it must refuse, and the database must go on there.

Left halfway:

```sql
RESTORE DATABASE osdy_e_half FROM DISK = N'<BACKUP>osdy_e_src.bak'
WITH MOVE N'osdy_e_src' TO N'<DATA>osdy_e_half.mdf', MOVE N'osdy_e_src_log' TO N'<DATA>osdy_e_half_log.ldf', NORECOVERY;
SELECT name, state_desc, create_date, DATABASEPROPERTYEX(name, 'Status') AS status_ FROM sys.databases WHERE name = N'osdy_e_half';
DROP DATABASE osdy_e_half;
SELECT DB_ID(N'osdy_e_half') AS gone;
```

Expected: `RESTORING`, and `DROP` works on it. Look at whether both files are gone.

### 5. Triggers of the restored database

```sql
USE osdy_e_tmp;
GO
CREATE TRIGGER e5 ON DATABASE FOR DDL_DATABASE_LEVEL_EVENTS AS
BEGIN RAISERROR(N'fired', 16, 1); ROLLBACK; END;
GO
CREATE SCHEMA e5a;
GO
DISABLE TRIGGER ALL ON DATABASE;
GO
CREATE SCHEMA e5b;
GO
EXEC sys.sp_addextendedproperty @name = N'e5', @value = N'x';
SELECT name FROM sys.schemas WHERE name LIKE N'e5%';
```

Expected: the first `CREATE SCHEMA` fails; `DISABLE` doesn't fire it, and the rest works: only `e5b`.

### 6. How much log the filling writes

```sql
CREATE DATABASE osdy_e_new;
GO
ALTER DATABASE osdy_e_new SET RECOVERY SIMPLE;
GO
USE osdy_e_tmp;
GO
CREATE TABLE osdy_e_new.dbo.ConTab (Id int NOT NULL PRIMARY KEY CLUSTERED, RTN varchar(20) NOT NULL, Nombre nvarchar(120) NOT NULL);
CREATE TABLE osdy_e_new.dbo.SinTab (Id int NOT NULL PRIMARY KEY CLUSTERED, RTN varchar(20) NOT NULL, Nombre nvarchar(120) NOT NULL);
GO
BEGIN TRAN;
INSERT INTO osdy_e_new.dbo.ConTab WITH (TABLOCK) (Id, RTN, Nombre)
SELECT s.Id, m.fresh, N'Marta Solís Paz' FROM dbo.Clientes AS s
LEFT JOIN osdy_anon.number AS m ON m.original = CONVERT(nvarchar(400), s.RTN) COLLATE Latin1_General_100_BIN2;
SELECT DB_NAME(database_id) AS db, database_transaction_log_record_count AS records, database_transaction_log_bytes_used AS bytes
FROM sys.dm_tran_database_transactions
WHERE transaction_id = (SELECT transaction_id FROM sys.dm_tran_current_transaction);
COMMIT;
GO
BEGIN TRAN;
INSERT INTO osdy_e_new.dbo.SinTab (Id, RTN, Nombre)
SELECT s.Id, m.fresh, N'Marta Solís Paz' FROM dbo.Clientes AS s
LEFT JOIN osdy_anon.number AS m ON m.original = CONVERT(nvarchar(400), s.RTN) COLLATE Latin1_General_100_BIN2;
SELECT DB_NAME(database_id) AS db, database_transaction_log_record_count AS records, database_transaction_log_bytes_used AS bytes
FROM sys.dm_tran_database_transactions
WHERE transaction_id = (SELECT transaction_id FROM sys.dm_tran_current_transaction);
COMMIT;
```

Experiment 2 must have run before the backup of 4, so that the copy has the lists. Expected: with `TABLOCK`, several times less. If they are alike, the space for the log has to count the largest table whole.

### 7. Progress of an `INSERT` in course, seen from outside

Session A:

```sql
USE osdy_e_tmp;
CREATE TABLE osdy_e_new.dbo.Lenta (Id int NOT NULL PRIMARY KEY CLUSTERED, Nombre nvarchar(120) NOT NULL);
BEGIN TRAN;
INSERT INTO osdy_e_new.dbo.Lenta WITH (TABLOCK) (Id, Nombre) SELECT Id, N'x' FROM dbo.Clientes;
-- Don't close it yet.
```

Session B:

```sql
SET LOCK_TIMEOUT 3000;
SELECT p.row_count, p.used_page_count FROM osdy_e_new.sys.dm_db_partition_stats AS p
JOIN osdy_e_new.sys.tables AS t ON t.object_id = p.object_id WHERE t.name = N'Lenta';
```

Then `COMMIT; DROP TABLE osdy_e_new.dbo.Lenta;` in A. Expected: B answers without waiting, with rows or at least pages. If it waits (1222) or says 0, only finished tables are shown.

### 8. Which errors quote values

```sql
USE osdy_e_tmp;
CREATE TABLE dbo.e8 (a varchar(5) NULL, b int NULL, c int NULL CONSTRAINT ck_e8 CHECK (c > 0), d varchar(20) NULL CONSTRAINT uq_e8 UNIQUE);
GO
INSERT dbo.e8 (a) SELECT Nombre FROM dbo.Clientes WHERE Id = 1;
GO
INSERT dbo.e8 (b) SELECT Nombre FROM dbo.Clientes WHERE Id = 1;
GO
INSERT dbo.e8 (c) VALUES (-5);
GO
INSERT dbo.e8 (d) SELECT 'OSDYMARCA' UNION ALL SELECT 'OSDYMARCA';
GO
DROP TABLE dbo.e8;
```

Expected: 2628, 245 and 2627 with the value in the message, 547 without it. Any other number that quotes one goes to the list.

### 9. Permissions of a `dbcreator`

With a login made for this, whose password isn't written here, and removed afterwards (`DROP LOGIN osdy_e_login`):

```sql
CREATE LOGIN osdy_e_login WITH PASSWORD = N'<password>';
ALTER SERVER ROLE dbcreator ADD MEMBER osdy_e_login;
```

Connected as `osdy_e_login`:

```sql
RESTORE DATABASE osdy_e_perm FROM DISK = N'<BACKUP>osdy_e_src.bak'
WITH MOVE N'osdy_e_src' TO N'<DATA>osdy_e_perm.mdf', MOVE N'osdy_e_src_log' TO N'<DATA>osdy_e_perm_log.ldf', RESTRICTED_USER;
GO
USE osdy_e_perm;
SELECT USER_NAME() AS me, IS_MEMBER(N'db_owner') AS is_owner, (SELECT COUNT(*) FROM dbo.Clientes) AS rows_;
EXEC sys.sp_addextendedproperty @name = N'osdy.anonymize', @value = N'run-9';
ALTER DATABASE osdy_e_perm SET RECOVERY SIMPLE;
GO
USE master;
SELECT * FROM sys.dm_os_volume_stats(DB_ID(N'osdy_e_perm'), 1);
DROP DATABASE osdy_e_perm;
```

Expected: `dbo`, 1, 5000, and everything works but the volumes (it asks for `VIEW SERVER STATE`). If it can't enter the restored one, the screen has to ask for `sysadmin`.

### 10. What a change in place leaves, and what a new database doesn't

```sql
USE osdy_e_tmp;
UPDATE dbo.Clientes SET Nombre = N'x', Notas = NULL;
CHECKPOINT;
BACKUP DATABASE osdy_e_tmp TO DISK = N'<BACKUP>osdy_e_tmp.bak' WITH COPY_ONLY, NO_COMPRESSION, INIT;
BACKUP DATABASE osdy_e_new TO DISK = N'<BACKUP>osdy_e_new.bak' WITH COPY_ONLY, NO_COMPRESSION, INIT;
GO
SELECT 'in place' AS which, CHARINDEX(CONVERT(varbinary(40), N'OSDYMARCA'), b.BulkColumn) AS utf16,
       CHARINDEX(CONVERT(varbinary(40), 'OSDYMARCA'), b.BulkColumn) AS ascii_, DATALENGTH(b.BulkColumn) AS bytes
FROM OPENROWSET(BULK N'<BACKUP>osdy_e_tmp.bak', SINGLE_BLOB) AS b
UNION ALL
SELECT 'new', CHARINDEX(CONVERT(varbinary(40), N'OSDYMARCA'), b.BulkColumn),
       CHARINDEX(CONVERT(varbinary(40), 'OSDYMARCA'), b.BulkColumn), DATALENGTH(b.BulkColumn)
FROM OPENROWSET(BULK N'<BACKUP>osdy_e_new.bak', SINGLE_BLOB) AS b;
```

Expected: in place, a place above 0 though no row has it; in the new one, 0 and 0. This is the proof behind the whole design, and how `real_anonymize` looks for leaks. Then the same on the new one's own files, offline:

```sql
USE master;
ALTER DATABASE osdy_e_new SET OFFLINE WITH ROLLBACK IMMEDIATE;
SELECT CHARINDEX(CONVERT(varbinary(40), N'OSDYMARCA'), b.BulkColumn) AS data_ FROM OPENROWSET(BULK N'<DATA>osdy_e_new.mdf', SINGLE_BLOB) AS b;
SELECT CHARINDEX(CONVERT(varbinary(40), N'OSDYMARCA'), b.BulkColumn) AS log_ FROM OPENROWSET(BULK N'<DATA>osdy_e_new_log.ldf', SINGLE_BLOB) AS b;
ALTER DATABASE osdy_e_new SET ONLINE;
```

Expected: 0 and 0. The names of the files may be others, or the service may not be allowed: note it.

### 11. Plan cache and Query Store

```sql
SELECT COUNT(*) AS plans, SUM(CASE WHEN CONVERT(nvarchar(max), p.query_plan) LIKE N'%OSDYMARCA%' OR t.text LIKE N'%OSDYMARCA%' THEN 1 ELSE 0 END) AS with_real
FROM sys.dm_exec_cached_plans AS c
CROSS APPLY sys.dm_exec_sql_text(c.plan_handle) AS t
CROSS APPLY sys.dm_exec_query_plan(c.plan_handle) AS p
WHERE t.text LIKE N'%osdy[_]e[_]new.dbo.ConTab%' AND t.text NOT LIKE N'%dm_exec_cached_plans%';
GO
USE osdy_e_new;
SELECT actual_state_desc FROM sys.database_query_store_options;
SELECT COUNT(*) AS ours FROM sys.query_store_query_text WHERE query_sql_text LIKE N'%osdy[_]anon%';
```

Expected: `with_real` 0; Query Store may be on by default in 2022, with 0 of our statements, since they ran from the temporary one.

### 12. Names inside a text, and the checks before filling

```sql
USE osdy_e_src;
CREATE TABLE dbo.e12 (Id int NOT NULL, Titulo nvarchar(200) NULL);
INSERT dbo.e12 VALUES (1, N'Llamar a Ana Lucía Mejía, mañana'), (2, N'Revisar contrato'), (3, N'ana  lucia mejia'), (4, N'Ana Pérez'), (5, NULL);
WITH real_names AS (SELECT v FROM (VALUES (N'Ana Lucía Mejía'), (N'Roberto Pineda')) AS x (v)),
texts AS (SELECT 0 AS id, v AS t, 1 AS is_name FROM real_names
          UNION ALL SELECT Id, LEFT(Titulo, 400), 0 FROM dbo.e12 WHERE Titulo LIKE N'%_ _%'),
clean AS (SELECT id, is_name, t AS whole, N' ' + REPLACE(REPLACE(REPLACE(REPLACE(t, N',', N' '), N'.', N' '), N';', N' '), N':', N' ') + N' ' AS t FROM texts),
words AS (SELECT c.id, c.is_name, c.whole, n.i,
                 SUBSTRING(c.t, n.i + 1, CHARINDEX(N' ', c.t, n.i + 1) - n.i - 1) COLLATE Modern_Spanish_CI_AI AS word
          FROM clean AS c JOIN osdy_anon.n AS n ON n.i < DATALENGTH(c.t) / 2
          WHERE SUBSTRING(c.t, n.i, 1) = N' ' AND SUBSTRING(c.t, n.i + 1, 1) <> N' '),
pairs AS (SELECT id, is_name, word AS a, LEAD(word) OVER (PARTITION BY is_name, id, whole ORDER BY i) AS b FROM words)
SELECT DISTINCT t.id FROM pairs AS t JOIN pairs AS r ON r.is_name = 1 AND r.a = t.a AND r.b = t.b
WHERE t.is_name = 0 AND LEN(t.a) >= 3 AND LEN(t.b) >= 3;
GO
-- A check and a filter over the changed values, with their own text.
ALTER TABLE dbo.Clientes ADD CONSTRAINT ck_rtn CHECK (RTN LIKE '0801%' AND LEN(RTN) = 15);
GO
DECLARE @sql nvarchar(max) = N'SELECT COUNT_BIG(*) AS broken FROM (SELECT s.[Id],
    CONVERT(varchar(20), m.fresh) AS [RTN] FROM dbo.Clientes AS s
    LEFT JOIN osdy_anon.number AS m ON m.original = CONVERT(nvarchar(400), s.[RTN]) COLLATE Latin1_General_100_BIN2) AS p
    WHERE NOT (' + (SELECT definition FROM sys.check_constraints WHERE name = N'ck_rtn') + N');';
EXEC (@sql);
ALTER TABLE dbo.Clientes DROP CONSTRAINT ck_rtn;
DROP TABLE dbo.e12;
```

Expected: rows 1 and 3. `broken` near 5000: the check's text works over the projection and counts.

### 13. Identity, `rowversion`, temporal

```sql
USE osdy_e_src;
CREATE TABLE dbo.Hist (Id int NOT NULL PRIMARY KEY, A int NULL,
    Desde datetime2 GENERATED ALWAYS AS ROW START HIDDEN NOT NULL, Hasta datetime2 GENERATED ALWAYS AS ROW END HIDDEN NOT NULL,
    PERIOD FOR SYSTEM_TIME (Desde, Hasta)) WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = dbo.Hist_old));
INSERT dbo.Hist (Id, A) VALUES (1, 1);
GO
CREATE TABLE osdy_e_new.dbo.Hist (Id int NOT NULL PRIMARY KEY, A int NULL, Desde datetime2 NOT NULL, Hasta datetime2 NOT NULL);
INSERT osdy_e_new.dbo.Hist WITH (TABLOCK) (Id, A, Desde, Hasta) SELECT Id, A, Desde, Hasta FROM dbo.Hist;
SELECT * FROM osdy_e_new.dbo.Hist;
GO
DELETE dbo.Clientes WHERE Id > 4990;
CREATE TABLE osdy_e_new.dbo.Clientes (Id int IDENTITY(1, 1) NOT NULL PRIMARY KEY, RTN varchar(20) NOT NULL, Version rowversion, Clave AS (UPPER(RTN)) PERSISTED);
SET IDENTITY_INSERT osdy_e_new.dbo.Clientes ON;
INSERT osdy_e_new.dbo.Clientes WITH (TABLOCK) (Id, RTN) SELECT Id, RTN FROM dbo.Clientes;
SET IDENTITY_INSERT osdy_e_new.dbo.Clientes OFF;
SELECT last_value FROM sys.identity_columns WHERE object_id = OBJECT_ID(N'dbo.Clientes');
GO
USE osdy_e_new;
DBCC CHECKIDENT (N'dbo.Clientes', RESEED, 5000);
INSERT dbo.Clientes (RTN) VALUES ('nuevo');
SELECT Id, Clave FROM dbo.Clientes WHERE RTN = 'nuevo';
```

Expected: the temporal row whole, `last_value` 5000, and the new row with 5001 and `NUEVO`.

### 14. Reading from a snapshot of a live database

```sql
CREATE DATABASE osdy_e_foto ON (NAME = N'osdy_e_src', FILENAME = N'<DATA>osdy_e_foto.ss') AS SNAPSHOT OF osdy_e_src;
GO
UPDATE osdy_e_src.dbo.Clientes SET Nombre = N'después' WHERE Id = 1;
SELECT Nombre FROM osdy_e_foto.dbo.Clientes WHERE Id = 1;
SELECT name, source_database_id, DB_ID(N'osdy_e_src') AS source_, is_read_only, user_access_desc, create_date FROM sys.databases WHERE name = N'osdy_e_foto';
ALTER DATABASE osdy_e_foto SET RESTRICTED_USER;
GO
USE osdy_e_foto;
CREATE TABLE osdy_e_new.dbo.DeFoto (Id int NOT NULL PRIMARY KEY, Nombre nvarchar(120) NOT NULL);
INSERT osdy_e_new.dbo.DeFoto WITH (TABLOCK) SELECT Id, Nombre FROM dbo.Clientes;
GO
USE master;
DROP DATABASE osdy_e_foto;
SELECT state_desc FROM sys.databases WHERE name = N'osdy_e_src';
```

Expected: the snapshot has the old name; its source is right; the source stays `ONLINE`. Whether `RESTRICTED_USER` is accepted on a snapshot isn't known: if not, whoever can read the source can read its snapshot, which is no more than today.

### At the end

`osdy_e_src`, `osdy_e_tmp` and `osdy_e_new` with `DROP DATABASE`, and by hand the three files `osdy_e_*.bak`.

---

## What remains risky

- **A column the person leaves as is by mistake** is the likeliest leak. Classifying, searching and confirming make it less likely; nothing makes it impossible.
- **Recognizing someone by the rest**: the largest debt, the only customer in a town, how many invoices. The invented name doesn't hide it.
- **The temporary copy** has everything for as long as the person decides, with other administrators able to read it, and outlives a crash of the app.
- **Names inside texts** are found by pairs of words: one surname alone isn't.
- **Time and space** on large databases, not measured.
- **SQL Server 2012 to 2019** aren't tested: the syntax is theirs by documentation.
- **Things of SQL Server this document doesn't name:** they don't come over, but the list of what is missing can lack them.

## Consequences

- **Good:** nobody can undo the change, not even us: there is no key, and the lists go with the temporary copy.
- **Good:** in the columns with a rule, a failure leaves a `NULL`, never the real value.
- **Good:** problems show before the new database exists.
- **Bad:** each table with changed columns is read twice, and the lists take space.
- **Bad:** the result isn't an exact copy of the structure. It serves to develop, not to measure performance.
- **Bad:** two runs give different people: a test written against one doesn't serve for the other.
