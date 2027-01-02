# ADR-0013: An anonymized copy is a new database, filled from a temporary one through tables of equivalences

- Status: accepted
- Date: 2027-01-01
- Affects: `core::sql::anonymize` (new), `core::sql::{dump, table_script, scripts}`, `features/database/anonymize` (new), `features/database/store.rs`
- Builds on: [ADR-0011](0011-native-sql-server-client.md) (T-SQL over TDS, nothing installed on the server). [ADR-0012](0012-isolated-database-assistant.md) doesn't change: the assistant gets none of this

Marks: **[K]** known or documented. **[E3]** seen in experiment 3, on SQL Server 2022. **[D]** a decision, not a fact about the server.

## Context

A developer takes a production backup to a test server and wants to work without leaking real data, customers' above all. SQL Server 2012 and later, tested on 2022.

Two failures matter, in this order:

1. Real data is left in the result and nobody knows.
2. An existing database is lost or harmed.

The person approved the screens (`design/database-next-tools/06-anonimizar.html`) and three later changes: invented addresses look real, identity numbers keep their format and stay unique where they were, invented phones start with 0, real values are looked for before the new database exists and again at the end, and the temporary copy with real data may exist while the columns are decided and is dropped by itself at the end.

Everything follows one rule: **the new database has only what the app wrote on purpose.** What the app doesn't know how to copy is absent and listed. It is never present and unnoticed.

## Decision

### The databases of a run

`run` is a random GUID. `xxxxxxxx` is 8 random hex digits, from the app's `getrandom`.

| Database | What it has | Ends |
| --- | --- | --- |
| `<source>_datos_reales_xxxxxxxx`, the **temporary** one | From a `.bak`: the restored copy, plus our schema `osdy_anon`. From a live database: only `osdy_anon` | Dropped at the end. When cancelled, the person chooses: dropped or left |
| `<source>_foto_real_xxxxxxxx`, only from a live database | A database snapshot: the source as it was at one moment, read-only | Dropped with the temporary one |
| The **new** one, with the person's name | Structure and changed data | Stays |

The equivalences (real value → invented value) live in `osdy_anon`, so they hold real data. They are never in the new database nor in a `#table`.

### Order of a run

1. **Write the local record** (below), then restore or take the snapshot, then mark.
2. **Classify** with a sample. The person decides every column.
3. **Prepare**: build the equivalences, then look for everything that would fail or leak. Nothing of the new database exists yet, so a finding costs nothing: its column goes back to "Sin decidir" with its reason.
4. **Review**: what is changed, what isn't copied, the findings, the space, the script.
5. Read the structure again: if it isn't the one that was decided, stop. **Create** the new database, closed to others and marked, and see that it has nothing: it starts as a copy of `model`.
6. Schemas, types, sequences, the functions that tables use, and the tables, each with its clustered index only.
7. **Fill**: one `INSERT … SELECT` per table.
8. Other keys and indexes, then checks and foreign keys, then views, procedures, functions and triggers.
9. **Check** in the new database.
10. Drop the temporary ones, after proving which they are, and see that they are gone. Only then open the new one to everyone and remove its mark.

The types keep this order (`script::{Ready, Copy, Checked}`): each is only given by the step before, with what all of its batches answered. Only the creation of a module may fail without stopping the run.

Step 8 comes after the data so triggers don't fire, no order of the tables has to satisfy the foreign keys, and the indexes are built once.

---

## 1. Structure: the existing script generator

[D] `core::sql::dump` already orders objects by dependency, writes modules, and names what it leaves out (`LeftOut`). It is reused with another data step. Two changes:

- `table_script::Parts` gives the clustered key or index apart from the other keys and indexes. Today `PRIMARY KEY` and `UNIQUE` go inside `CREATE TABLE`.
- `dump::structure` takes `Dump`'s order and its scripts, and gives batches and data instead of a file: what goes before the rows, each table with its columns, and what goes after.

What uses something that isn't copied goes the same way: before the rows it is absent and listed (a table whose default calls a function that isn't there), and after them it is tried and listed. Triggers, of tables and of the database, come over **off and stay so**: what they do is for the original, and the person turns on the ones they want.

| Rejected | Why |
| --- | --- |
| `DBCC CLONEDATABASE` | From 2012 SP4, 2014 SP2 and 2016 SP1 [K]. It brings everything and we would have to remove what is real: histograms (`NO_STATISTICS` from 2016 SP1), Query Store, users and permissions. What a later version adds would come without notice. It needs `sysadmin`, and Microsoft doesn't support the result as an ordinary database [K] |
| Changing the restored copy in place | The old values stay in the log, ghost records, free space inside pages (a `.bak` takes whole allocated pages), version store, statistics and Query Store [K]. After an `UPDATE` of every row, the old name was still in the bytes of its backup [E10]. No statement cleans all of them for sure |
| `SELECT … INTO` | It loses keys and defaults, and can't be told which type to keep for changed columns |

### What happens to each thing

"Listed" means on the Review screen, under "No se copia", before **Empezar**, and again in the report.

| Thing | In the new database |
| --- | --- |
| Identity | Values kept with `IDENTITY_INSERT`, then `DBCC CHECKIDENT (…, RESEED, …)` from the last one **written**: the source's own says how many were deleted |
| Tables with nothing to insert (only `rowversion` or computed) | As many rows, written by the server (`MERGE … INSERT DEFAULT VALUES`) |
| `rowversion` | Made again by the server. A `binary(8)` elsewhere that saved one no longer matches: listed |
| Computed columns | Never inserted. The server computes them from the changed values |
| Sequences | From their current value, as the generator writes them today |
| Alias types | Copied |
| Table types | The generator doesn't write them. They and the modules that use them: listed |
| What reaches out: synonyms, names of 3 or 4 parts, `OPENROWSET`, `OPENQUERY`, `OPENDATASOURCE`, `BULK INSERT`, `EXEC` of a text, `sp_executesql`, `xp_…` | **Left out and listed**; the person can include each. They may read or write the original. What the tables use and is left out takes its tables with it, also listed |
| Triggers | Copied, off, and listed |
| Checks, defaults, filters of indexes, computed definitions, modules | Copied as they are. Their texts, long numbers and comments are compared with the real values (section 4) |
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
    cap      decimal(38, 0) NULL,     -- the smallest maximum of the integer and money types it is in
    canon    varchar(64)   COLLATE Latin1_General_100_BIN2 NULL,  -- see "same value"
    zeros    int           NULL,
    how      tinyint       NULL,      -- 0 invented, 1 may coincide with a real one, 2 kept (only zeros)
    fresh    nvarchar(400) COLLATE Latin1_General_100_BIN2 NULL);
CREATE TABLE osdy_anon.number_canon (
    canon   varchar(64) COLLATE Latin1_General_100_BIN2 NOT NULL PRIMARY KEY,
    pattern varchar(64) COLLATE Latin1_General_100_BIN2 NULL,
    cap     decimal(38, 0) NULL,      -- the smallest of its originals
    seed    binary(64) NULL,
    round   int NULL,
    how     tinyint NOT NULL DEFAULT 0,
    fresh   varchar(64) COLLATE Latin1_General_100_BIN2 NULL);
```

The other kinds have the same shape. Their `canon` is `nvarchar(400)`, in the collation said below, and a `room` (the shortest column the value is in) takes the place of `cap`. Gathering fills `original` and `cap` or `room`; the rest is the rule's.

Each table is read once per kind, whatever its columns:

```sql
MERGE [temporal].osdy_anon.number AS m
USING (SELECT x.v, MIN(x.most) AS most
       FROM [dbo].[Clientes] AS s
       CROSS APPLY (VALUES
           (CONVERT(nvarchar(400), s.[RTN]) COLLATE Latin1_General_100_BIN2, NULL),
           (CONVERT(nvarchar(400), s.[CuentaBancaria]) COLLATE Latin1_General_100_BIN2, 9223372036854775807)) AS x (v, most)
       WHERE x.v <> N''
       GROUP BY x.v) AS d
ON m.original = d.v
WHEN MATCHED AND (d.most < m.cap OR m.cap IS NULL AND d.most IS NOT NULL) THEN UPDATE SET cap = d.most
WHEN NOT MATCHED THEN INSERT (original, cap) VALUES (d.v, d.most);
```

Money is converted with style 2. `CONVERT` cuts without a word, so a column whose real longest value passes 400 characters (64 for numbers) doesn't take these rules: it goes back to undecided.

### What counts as the same value

| Case | What happens |
| --- | --- |
| `NULL`, empty, only spaces | Stay as they are. They aren't a person's, and `NULL` has a meaning |
| Trailing spaces, `char(20)` and `varchar(20)` | The same: `=` ignores them, `BIN2` included [E3] |
| `0801-1985-02341` and `0801198502341` | The same number: `canon` is what is left without the signs of ASCII. Each keeps its own separators |
| varchar `'001'` and int `1` | The same number: leading zeros go out of `canon` and are put back. The first digit drawn is never 0. So `'001'` → `'007'` and `1` → `7`, and a join by either still works |
| `ana@x.hn` and `ANA@X.HN` | The same where the collation says so |
| `Á-1` and `A-1`, where the collation says so | The same, numbers and phones too: a foreign key takes them for one |
| Two collations in one kind | `canon` uses the least sensitive of its columns' (`COLLATIONPROPERTY(…, 'ComparisonStyle')`). Columns tied by a foreign key always have the same one [K] |
| A unique column that tells `ABC` from `abc` | Letters keep their case, so numbers stay unique. For the other kinds the uniqueness check below finds it |

There is **one list per kind for the whole database**, not per table. So columns related without a foreign key match if they have the same rule, and the screen offers the same rule to columns with the same name.

**Not kept:** a relation *between* values. An RTN that has the identity number inside no longer has it. `NombreCompleto` doesn't match `Nombre` + `Apellido` elsewhere. An email doesn't match its person's name. The screen says it.

### Rule: number with the same format

`pattern` is `canon` with `9` for digits and `A` for letters. The code is `core`'s `rules::draw`, the one of experiment 2 with `cap` added: 200,000 different numbers took 24 s and one round, with no repeats, no real one and the same lengths [E2]. Each row gets its own random bytes [E1].

1. `canon`, `zeros` and `pattern`, by characters.
2. Per pattern, the space is `S = 9 · 10^(d−1)` if all are digits, and `26^letters · 10^digits` otherwise, or what fits under `cap`. `u` is how many different ones there are.
3. **If `4u ≤ S`**, draw. Each round draws for those that lack one and throws away those that equal a real number, another drawn one, or pass `cap`. At least half of the draws are good, so 60 rounds are more than enough. If any is left, the run stops here, before the new database.
4. **If `4u > S`** there aren't enough numbers, as with codes of 3 digits. The same codes are **dealt**: in a random order, each takes the next one's, among the ones with the same `cap`. One alone has nobody to change with, and the run stops here. They stay unique and in format, and none keeps its own. But they are codes that exist, so for these the app **can't** say that no original is left. How many were dealt, how many stay and how many can be repeated is counted for each column before creating, and the person accepts it.
5. Put back zeros, separators and the case of letters.

An `int` of 10 digits can't pass 2,147,483,647: for a capped number as long as its cap, the first digit is drawn from 1 to the cap's first.

- Any integer, `decimal`, `money` or text column can take it. In an amount the sign, the point and the count of digits stay, so the **order of magnitude stays**: a salary of 31,750 is still of five figures. Said in the detail. `float` and `real` don't take it.
- A letter of any alphabet changes for one of A to Z: `Ñ-123` could tell who it is. So does any other character that isn't a sign of ASCII. Only zeros and signs (`000`, `-`) are nobody's and stay: `draw` ends with an error if any value has no invented one or kept its own.
- **Check digits may not be valid** (cards, IBAN, national documents with one): nobody looks at them. Nor are the year or the town inside an identity number. An application that validates them may refuse them. The person asked for the format, not the algorithm. In exchange nearly none is someone's real number.

### Rule: phone with the same format

As numbers, in its own list, with three differences:

- A known country code after `+` (`502` to `507`, `1`, `52`, `34`) stays and isn't in `canon`, so `+504 9987-1204` and `9987-1204` are the same phone. So is `(504) 9987-1204`, when what follows has exactly the digits of a number of that country: with fewer, what is in parentheses may be a city's, and with more it is part of the number. Without the `+` or the parentheses, `504 9987-1204` is another number.
- The first digit of the rest becomes `0` (`1` if some column of the kind is numeric, which would lose the zero). An invented phone can be a stranger's, and a test application sends messages. No national number in the region starts with 0. The cost: an application that checks the first digit refuses it. Under 7 digits it is an extension or an emergency's, and is drawn as a number.
- The zeros before it stay in `canon`: with them put back, an invented `0123-4567` could equal a real one.

### Rule: invented email

```sql
w.text + N'.' + CONVERT(nvarchar(20), 1000 + r) + N'@correo.invalid'
```

`r` is the place in a random order, so it never repeats. `.invalid` is reserved and never resolves (RFC 2606) [K]. The word is a name without accents, or `u` where it has no room; with less than 24 characters the rule isn't offered. One that is already in the source, which may be an anonymized copy, is drawn again. Everything that isn't empty changes, `N/A` included.

### Rule: invented name

`word` has Spanish words of Honduras and Central America, written for this, still to be read by a person: 120 given names, 150 surnames, 30 openings and 200 words for companies. The commonest names of the region aren't among them, since with them presidents and singers come up: they are in another list, only to recognize real names.

- Column kinds: whole name, given name (`Nombre` in a table that also has `Apellido`, `PrimerNombre`), surname, company. Each has its list.
- Whole: given name and two surnames (2.7 M), with two given names when `4u > S` (321 M). Two bytes of `seed` choose each word. It is drawn in rounds like numbers, so it never equals a whole real name and never repeats. A company is `Comercial Ceiba y Roble` (1.2 M), with one word more when they aren't enough (238 M).
- Given names and surnames alone repeat and coincide with others' real ones: there is no other way. Only the value's own is avoided, and they always have `how = 1`.
- **Gender isn't guessed.** A woman may be called Óscar. Guessing would fail often and would say something about the real person.
- Room: 34 characters for the whole form (45 with two given names), 22 for one surname, 10 for a given name alone, 11 for a surname. Companies: 37 (49 with the third word), 24 for `Comercial Ceiba`, 10 for the word alone. Under that it isn't offered, and the short forms, which repeat and have `how = 1`, aren't for a unique column. `core` tests that no form of any word passes its room.

### Rule: invented address

`Col. Los Almendros, 7.ª calle, 12 avenida, casa 4410`: 80 invented places, street 1 to 30, avenue 1 to 25, house 1 to 9999. In rounds, in both forms, so it never equals a real one of the database nor repeats; without enough of them the run stops. In less than 53 characters, `Col. Los Almendros, casa 4410`; in less than 29, not offered. It **doesn't keep the city**: another column may still have the real one, as the limits say.

### Rule: shifted date

[D] The shift is **per day**, equal in all tables: a `day (original date PRIMARY KEY, shift smallint)`, with a random shift from −180 to 180, never 0 but for the days that stay.

```sql
DATEADD(day, d.shift, s.[FechaNacimiento])   -- the time of the day stays
```

- The same birth date gives the same one everywhere.
- A past day never goes to the future: the shift changes sign. A future one may come to the past. Nor out of the type: `smalldatetime` and `datetime` have their own start.
- Days that mean "none" stay: 1753-01-01, 1900-01-01, 9999-12-31 and the type's first and last.
- Rejected: one shift for the whole run (one known birth date undoes all), and one per person (which columns make a person isn't known).
- **Not kept:** the distance between two dates of a row. The detail of a column warns if its table has another one with the rule. Someone may turn 17. And it's still near: the year and the age can almost be guessed. Said in the detail.

### Fixed text, empty, as is

- **Fixed text:** only text columns, not in a unique index by itself, no longer than the column.
- **Vaciar:** `NULL`; `N''` or `0x` if it doesn't take `NULL`. Not offered for other `NOT NULL` types, nor for a column in a unique index by itself. Nor is the shifted date: two days may meet.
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
- Longest values: measured in the same pass, in UTF-16 (`LEN` counts an emoji once in some collations).
- A new value, or the fixed text, with letters that the column's code page lacks: the server would write others without a word. Found before, and it stops.
- The fixed text is compared with the known real values (the lists searched in section 4), and with the column's own. One that is equal to any stops it, and the column goes back to undecided: another text has to be written. A person who is in two columns is known only by the pairs of words of section 4: a text whose pairs are all among them stops it too. One that only has a real value inside is a finding, as in any text.

---

## 3. Classification

Pure, in `core`, from names and a sample. `TABLESAMPLE (5000 ROWS)` with `TOP (1000)`, and the first 1,000 if that gives fewer: only the first rows would be the oldest ones, often tests. Each text is cut at 200 characters. The sample stays in memory; after classifying, only three values per column are kept to show them, until the wizard closes. With more than 2,000 columns each table gives fewer rows, 100 at least.

**By name.** Without accents, in words (by `_`, case changes and digits). The long words count anywhere, also glued (`vcnombre`, `TELEFONOCASA`); the short ones, whole. So no prefix has to be known. The whole dictionary is `names.rs`; the first of these that matches decides:

| Kind | Words |
| --- | --- |
| Private, undecided | salario, sueldo, latitud, longitud, foto, huella, clave, password, token, diagnostico, religion, sexo… |
| Free text, undecided | nota, observacion, comentario, mensaje, detalle… |
| File name, undecided | archivo, adjunto, ruta, url… |
| Email | correo, email, mail |
| IP (Vaciar is proposed) | direccionip, ipaddress, ip |
| Phone | telefono, tel, celular, cel, movil, phone, mobile, fax, whatsapp |
| Number | identidad, dni, rtn, cedula, pasaporte, licencia, nit, nss, ssn, dui, rfc, ruc; cuenta, cta, iban, tarjeta, card; placa, poliza, matricula |
| Birth | nacimiento, birth, dob, nac |
| Address | direccion, domicilio, address, calle, colonia, barrio, dir, addr |
| User name, undecided | usuario, username, user, login |
| Company | razonsocial, empresa, company, proveedor, supplier, patrono |
| Given name, surname | primernombre, firstname; apellido, surname, lastname, ape. `Nombre` is a given name if its table has a surname |
| Person | nombre, nom, name, titular, beneficiario, cliente, contacto, arrendatario, aval, fiador, conyuge, representante, empleado, paciente, firma, customer, holder… |

- [D] No word is ambiguous enough to be let go: `name` or `dir` without a sample that confirms them is asked, as `nombre`.
- A name counts only if the type could hold it: `CorreoEnviado bit` and `SaldoCuenta decimal(18, 2)` have no signs. Nor does `CuentaId`, if it is a number and the sample has none of 7 digits: it's the key of a row.

**By sample.** `f` is the share of non-empty values with the shape. Strong shapes: email, IP, IBAN (with its check), card (15 or 16 digits, Luhn), Honduran identity or RTN, also without its first zero. Weak ones: 8 digits or a `+` as a phone, a first word from the list of names or two from it, `Col.`/`Bo.`/`Res.` or street and number, and 9 to 14 digits alone.

| Name | Sample | Result |
| --- | --- | --- |
| Yes | `f ≥ 0.8` of at least 20 values | Proposed rule |
| Yes | less, or fewer values | Undecided: "¿Nombre?" |
| Yes | strong for another rule, `f ≥ 0.8` | Undecided: they contradict. A `CodCliente` with identity numbers is here |
| Yes | its rule doesn't fit in the type, or would repeat in a unique column | Undecided |
| No | strong, `f ≥ 0.8` | Proposed rule |
| No | strong, any value under that, also inside a text | Undecided: mixed |
| No | in a text, one name with its surname, phone, email or identity, even inside | Undecided |
| No | weak, `f ≥ 0.3` | Undecided |
| No | dates, 8 of 10 from 15 to 110 years ago and of 3 years or more | Undecided: they look like births |
| Any | letters that aren't Latin | Undecided: no name in them is in the lists |
| No | text, fewer than 20 values and more rows than the sample | Undecided: too few |
| No | none | Proposed to stay as is |

For a person, `f` counts what could be a name, and three of each ten have to have a known name or surname: `Silla ejecutiva` could be one, and isn't.

**Always undecided**, whatever its name: XML, JSON (any value starts with `{` or `[`), binary, `sql_variant`, `hierarchyid`, `geography` and `geometry`, CLR types, any type this app doesn't know, and a text or number without values in the sample. **Free text** too (`max`, over 255 declared, or a fifth of the sample with 4 words or more), but when its name and its sample agree: whole names and addresses have 4 words, and changing a whole cell leaks nothing. A column that is empty **in the whole table**, asked to the server, stays as is. What the server writes (computed, `rowversion`) isn't decided.

A column without signs is asked as well if another table has one with its name whose **data** are personal, but for names as `Codigo` or `Numero`.

Reviewable with thousands of columns:

- Foreign keys aren't decided apart. Columns tied by them make a group (also in chains, cycles, composite keys and to themselves), with one rule, shown on the referenced one. In a group, a rule one member can't take isn't offered, and what is unique in one is in all. If the referenced one has a proposal and the others don't propose another, it is the group's; otherwise any doubt is the group's.
- A choice is offered to the others with the same name and kind, as drawn.
- The check of a column is its decision: checked, it changes; unchecked, it stays. A table's and the header's are of all of theirs that the list shows, with the filter on too. Checking an undecided one gives it its suggested way, and one without signs a number with its format, a date shifted, or nothing at all.
- "Quedan igual" shows texts first, then whole numbers of 7 to 14 digits, then the rest: what could be wrong is on top, of the tables and inside each. A table is drawn once, with all of its own under its check.
- **A column that looks personal, or that the app couldn't decide, and stays as it is** is allowed and never silent: it is told with how many as soon as it is unchecked, in every filter, and the review lists each one (`Trouble::Personal`, `Script::personal`), to be marked as read as any finding. What was proposed to stay isn't asked again: it has its own list, and going on to the review confirms it.
- **Nothing starts** with an undecided column, or with one of those without its mark. `core` refuses to write the script; it isn't only a disabled button.

---

## 4. Looking for real values

### Before creating anything: the columns that stay as they are

`INSERT … SELECT` copies these columns as they are, so looking in the source is the same as looking in the result, in time to decide. All text columns that stay, and integers of 7 digits or more:

1. **The whole cell** equals a real value from the lists (phones, emails, whole names, and numbers of 6 characters or more). Hash join, all rows.
2. **Something with the shape of an email** inside, all rows: `LIKE N'%_@_%._%'`.
3. **Real names inside a text:** the first 400 characters split in words, and each pair of adjacent words (3 letters or more) compared with the pairs of the real names, and of the given name and surname that a table has in two columns. All rows up to 1 million per table, a sample of 1 million above. [E12]
4. **Phones and numbers inside a text:** 8 digits or more once `-` and spaces are out. Same limit.
5. **A real value among the words of a text**, of 6 characters or more: `OSDY-0801-X`, or a company of one word. Same limit.

Anything found returns the column to undecided with its count: "12 filas tienen el nombre o el correo de un cliente". The person can still leave it: false alarms exist (`San José`).

[D] Asked and confirmed: it goes before creating, when deciding otherwise still costs nothing, and the check at the end is another one.

The code that is copied (modules, defaults, checks, filters, computed columns), taken apart with `tokens.rs`, is looked at in the same four ways: each text, each comment, and each number of 6 digits or more. What is found is listed with its name, not changed. A value made of pieces (`'An' + 'a'`) isn't found.

### At the end, in the new database

| Check | How | Cost |
| --- | --- | --- |
| Rows | `COUNT_BIG(*)` of each table on both sides | One scan each |
| The rows | What was expected, from the source and the lists, `EXCEPT` what is there, and the other way round, with every difference of case and accents. Without what the server writes and what was emptied. `EXCEPT` takes equal rows as one: with the count above, a row that is missing or that nobody expected is seen, but not that one is there once more and another equal pair once less | Each table read twice more, and sorted |
| Triggers | None is on | |
| Nothing lost | `COUNT_BIG(column)` of each changed column on both sides, except emptied ones | The same scan |
| No original left | Each changed column joined with the originals of its kind where `how = 0`: must be 0 rows. All rows | One hash join per column |
| Only invented | Each value that isn't empty is in `fresh` of its kind. All rows, also for given names, dealt codes and dates | The same |
| Foreign keys | Created `WITH CHECK`: the server read them. The ones untrusted in the source are counted apart | Part of step 8 |

If one fails, the new database **isn't ready**: it stays closed to others, the screen says what was found and offers to drop it. That would be an error of the app, not a decision for the person.

### What it proves

| It proves | It doesn't |
| --- | --- |
| In the columns with a rule, no cell equals one of the real values it replaced (but for dealt codes, and given names, surnames and dates, which coincide) | That a column left as is has nothing personal |
| Every table has as many rows as the original, with the same different ones that were expected, and every key that the original had checked points to something | That nobody can be recognized by amounts, dates, city or how many invoices they have |
| Before creating, and not again at the end: in the columns left as is and in the code, whole values and emails weren't found, or the person marked them | Names written in another way, nicknames, initials, what is inside images, and texts beyond what was looked at |

Words for the result: "sin coincidencias en lo revisado" (`script::NO_MATCHES`). "En las 92 columnas cambiadas no se encontró ningún valor original." For the rest: "Antes de crear la base nueva, y no otra vez al final, se buscaron nombres, correos, teléfonos y números conocidos en las 2.394 que quedan igual y en el código que se copia", with what was sampled. Never "no hay datos reales", nor "anónima" as a legal guarantee: for the law it is likely **pseudonymized** data.

### Real data elsewhere

| Where | What we do | What is left |
| --- | --- | --- |
| Statistics, Query Store, plan cache | Statistics aren't copied. In our statements there are no real values: they are only names of columns. Query Store was on by default in the new one, with none of our statements [E11]. In the plan cache there was no plan of ours left to look at | The plan cache keeps the structure |
| `tempdb` | No real value is saved there by us | Sorts, joins and spills do write some. Its pages are reused and its files made again on restart, without wiping. Said in the report |
| The files of the temporary ones | `DROP DATABASE` deletes them | The disk's sectors aren't wiped. Nor are the server's own backups or the machine's, if one ran meanwhile |
| Log of the new one | Never had a real value, but for the columns left as is | |
| `msdb` | Nothing | The restore's history: names and paths, no data |
| The `.bak` | Reminded with its path, as drawn | It still has everything |
| Error messages | Many quote values: 2627, 2628, 245 [E8], 2601, 8114 [K]. So the server's words are only on the screen, for all of them. The app's log and the report get `script::Failure`: number, step and place. No `Debug` of a batch, a decision, a sample or an object shows its text | |
| App: history, library, assistant, phones | The wizard writes nothing in them and isn't on the phones. Its script is only read in the page: in an editor it could be run, and out of a run it makes the lists again and a new database that no record knows | |
| The server's audits, Extended Events, replicas | Nothing | What the server's administrator has on |

---

## 5. Not losing or harming anything

**Creating.** `RESTORE` **never** has `REPLACE`, and every file goes to a new name with the random suffix (`move_files`). That isn't enough: **without `REPLACE`, a restore overwrites an existing database in `SIMPLE` recovery when the backup is of its same family** [E4]. (In `FULL` with its log unsaved it refuses, 3159; with a backup of another family, 3154.) So the restore's own batch looks first, and refuses:

```sql
USE [master];
IF DB_ID(N'ventas_datos_reales_7f3a91c2') IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database with this name: nothing was restored.', 16, 1);
    RETURN;
END;
RESTORE DATABASE [ventas_datos_reales_7f3a91c2] FROM DISK = N'…'
WITH FILE = 1, MOVE …, RESTRICTED_USER, STATS = 5;
IF @@ERROR <> 0 RETURN;
-- READ_WRITE if it came read-only, its triggers off, the mark, and which one it is.
```

Between both somebody else could still make one, but not by chance with those 8 random digits. The new one is made the same way: `DB_ID` first, since only the server knows if two names are the same one, then `CREATE DATABASE`, closed and marked in the same batch. Every file of the backup must have a new place of its own, or there is no script. The app only considers its own a database whose creation it saw succeed. The Restore form gets the same check when it isn't replacing.

`RESTRICTED_USER` goes in the restore itself: there is no moment when it's open. It lets in `sysadmin`, `dbcreator` **and the copy's own `db_owner` members**, who may have a login with the same SID here [K]. So the screen says "administradores y dueños de la base", not "solo administradores".

In the same batch as the restore: `READ_WRITE` if it came read-only, `DISABLE TRIGGER ALL ON DATABASE` (production's triggers fire with what we create, and `DISABLE` itself doesn't fire them [E5]), and the mark, over the one that a backup of another run would bring:

```sql
EXEC sys.sp_addextendedproperty @name = N'osdy.anonymize', @value = N'<run>';
```

Then, already with the proof below: `RECOVERY SIMPLE`, the server's compatibility level, and security policies off.

The app reads back `database_id` and `create_date` and saves them. Renaming a database changes its `create_date` [K] and keeps its number.

**The local record** (`run::Record`), one file per run in the app's data folder, written **before** the restore: the run, the server's own name and login as the server says them, what was about to start, and the names of its databases, each with its number and `create_date` once known. No table, column, value nor message. It goes when nothing provable is left.

If it can't be written, nothing goes on.

**What was decided, saved** (`saved::Saved`), when the person asks for it: one file per server and database in another folder of the app's. For a backup, the database is the one inside it. The file's name is a digest of the server's own name and the database's, and neither is inside. It has its version, the day, and for each column its schema, table, name, type and way. **No value is ever in it.** Nor is a fixed text: the run only compares it with the values of the columns that change, so it could still be one of a column that stays. Its column comes back undecided, and says why.

It comes back by itself when the columns of that database are read, saying from when, and is only what the page starts with:

- A column it doesn't know, or that has another type or can't take its way any more, comes as it is proposed today, or undecided, and is told apart. The type is compared whole, with its length, precision and scale. So is told one that had a way of its own and goes with another by a foreign key now. The ones that are gone are counted.
- What nobody had decided, and a fixed text, come back undecided whatever is proposed today, however many times it is saved.
- It skips no check: the lists, the searches and the review are made again, and no mark of the review is saved, so the personal columns it leaves as they are have to be marked again.
- One that can't be read is told and not used: with another version, without a date, or over 4 MB, which isn't even read. It blocks nothing, and another can be saved over it.
- "Usar la guardada" reads it again: another window may have changed it, or forgotten it.
- Forgetting it takes the file out, and leaves what is decided in the page.

**Proof before every write, change of options and `DROP`**, in the temporary and in the new one. In the same batch, by the server (here, a `DROP`; what has to be alone in its batch goes in an `EXEC`):

```sql
USE [master];
DECLARE @found nvarchar(36);
IF DATABASEPROPERTYEX(N'ventas_datos_reales_7f3a91c2', N'Status') = N'ONLINE'
    EXEC [ventas_datos_reales_7f3a91c2].sys.sp_executesql
         N'SELECT @found = CONVERT(nvarchar(36), value) FROM sys.extended_properties
           WHERE class = 0 AND name = N''osdy.anonymize''',
         N'@found nvarchar(36) OUTPUT', @found OUTPUT;
IF @found IS NULL OR @found <> N'<run>' OR NOT EXISTS (
    SELECT 1 FROM sys.databases WHERE name = N'ventas_datos_reales_7f3a91c2' AND database_id = 7
      AND CONVERT(nvarchar(30), create_date, 126) = N'<created>')
BEGIN
    RAISERROR(N'This is not the database this run made: nothing was done.', 16, 1);
    RETURN;
END;
EXEC (N'USE [ventas_datos_reales_7f3a91c2];
IF DB_ID() = 7
    AND EXISTS (SELECT 1 FROM sys.databases WHERE database_id = DB_ID()
      AND CONVERT(nvarchar(30), create_date, 126) = N''<created>'')
    AND EXISTS (SELECT 1 FROM sys.extended_properties WHERE class = 0 AND name = N''osdy.anonymize''
      AND CONVERT(nvarchar(36), value) = N''<run>'')
    ALTER DATABASE CURRENT SET SINGLE_USER WITH ROLLBACK IMMEDIATE;');
IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name = N'ventas_datos_reales_7f3a91c2' AND database_id = 7
      AND CONVERT(nvarchar(30), create_date, 126) = N'<created>' AND user_access = 1)
BEGIN
    RAISERROR(N'It could not be taken, or another database has this name now: it was not dropped.', 16, 1);
    RETURN;
END;
DROP DATABASE [ventas_datos_reales_7f3a91c2];
SELECT COUNT_BIG(*) FROM sys.databases WHERE name = N'ventas_datos_reales_7f3a91c2';
```

The `DROP` takes the database from inside it. While the session is there nobody can rename it [K], so the one that is looked at is the one that is closed, and if another took the name since the proof, its access isn't changed and its sessions aren't cut. It is an `EXEC` because a batch with the `USE` of a database that isn't online doesn't start, and because the session is back in `master` when it ends, whatever happened. From there the name, the number, the time and that it is closed (`user_access`) are looked at again, and only then it is dropped.

**What isn't atomic:** a database can't be dropped from inside. Between that last look and the `DROP`, a few instructions in the same batch, an administrator could enter ours, rename it and give its name to another, which would be dropped if nobody was using it. The same instant is between the proof and what follows it in the other batches, `MULTI_USER` at the end included.

- The random mark is the proof. Name, number and date are a second one. `database_guid` and the recovery fork were rejected: they come from the backup, or change for reasons of their own, and prove nothing that the mark doesn't. A wrong mark was refused, and so was a copy that had been restored over [E4].
- A snapshot can't have a mark, nor `RESTRICTED_USER` (5093) [E14]: whoever can read the source can read it, which is no more than before. Its proof: `source_database_id` is the source's, plus name and date. Dropping it never touches the source [K].
- Without proof, and only when its answer was lost and so no number was ever recorded (left `RESTORING`, or not marked yet), the app **doesn't drop by itself**: it shows name, date and size, and asks to type the name, as Restore does.
- After it, the name must be gone: the batch itself counts it. If not, the end isn't "Lista": "la copia con los datos reales sigue en el servidor", in red, with **Borrar**.
- It is dropped online: dropping an offline database leaves its files [K]. One that is offline is never dropped: it is told, to be brought online by hand, as its mark can't be read either.

**Space.** Asked before each step, with `sys.dm_os_volume_stats`:

| Before | Needed |
| --- | --- |
| Restoring | `Size` in `FILELISTONLY`: the data files on the disk of the server's folder for data, the logs on the one for logs, added up when it is the same one. If one of the disks is known to have less, it doesn't start, and says what that one needs and has. The server checks it too (3257) [K] |
| Taking the snapshot | Only what is left free below, on the disks of the source's data files, where the snapshot's go: it takes what changes in the source meanwhile [K], which nobody knows before. Asking for the source's whole size would refuse large databases that have room |
| Preparing | 2 KB per value, as if all were different, its log included: told, and stops nothing (`Run::lists_room`). Measured with 200,000 identities: some 400 MB [E2] |
| Creating | Used pages of the copied tables + 1.2 × the largest index + 10%: told in Review, and stops nothing |

What the lists' 2 KB are made of wasn't measured: by their types the two rows are under 400 bytes, and the rest is likely the log of each step and pages split when the rows grow. What is cheap is done: every statement is its own transaction, so the log is reused between them, and the 64 random bytes aren't written before the round that uses them. Packing them more isn't worth it until `real_anonymize` measures which part is which.

If the volume can't be read (permission, no database there yet, or the server gives no name of it), it says so and lets it go on. 5% of the disk is left free for the rest of the server, never under 2 GB nor over 10: 5% of a large disk was more than the whole copy, and stopped it. The server only tells of the disks that already have files of some database: a folder that is a mount point of its own without any is taken for the disk it hangs from. It is asked for on each of those disks on top of what goes there before starting, and during the filling, under it, it stops before the next table.

**When it is cut** (`anonymize/run`). Whatever happens, at any step, the run does the same:

1. Nothing was made yet: it ends, and there is nothing to clean.
2. Otherwise it **looks** at the server: that it is the one of the record, by its own name, and what there is with one of the recorded names, with one of the recorded numbers or with the run's mark, whatever it is called now. The mark is read in every database that is online and that the login can enter. If the connection was lost, it asks for another first.
3. It says what there is and **waits**. It drops nothing by itself.

| What there is | How it is known | What can be done |
| --- | --- | --- |
| Ours | The run's mark, and the recorded number and date unless that answer was lost. Under another name, the mark and the number. A snapshot: its source, number and date | Dropped, with the proof in the same batch: the real data first, then the new one. The run only goes on with the ones that keep their name |
| Without proof | No number was recorded, as its answer was lost: the run's random name, online and read without its mark, or not online, as one left `RESTORING`; or a snapshot | Only when the person writes its name, and only the one they saw (number and date) |
| It can't be known | It isn't seen, and the login can't see others' databases (`VIEW ANY DATABASE`). Or its mark couldn't be read, being online or offline: that isn't not having it. Or it has the run's mark and isn't the one recorded, or is the one recorded and has lost its mark | **Never dropped**. Told, and the record stays |
| Another's | One of the run's names, with another number, date or mark than the recorded ones, or without our mark under the name that was wanted for the new one | **Never dropped**. Told |
| Finished | The new one, open, without its mark, with the recorded number and date | Nothing: it is done |

| Cut | What the person can do |
| --- | --- |
| **Detener**, an error, or a lost connection | Drop what is ours (the default), go on from there, or leave it for another day |
| … while restoring | Only drop or leave |
| … reading, or making the lists | Go on: it reads, or makes the lists, again from the start |
| … an error inventing a list | Go on: back to the decisions |
| … from creating the new one until it is checked | Go on: the new one is dropped by proof, the structure is read again, and it fills from the first table with the same decisions and lists |
| … dropping or opening | Go on from there |
| A check found something, or the source changed | Only drop or leave: it would be so again |
| Closing the app, or disconnecting | `Run::leaves_something` says if it has to ask: keep working, or stop and drop. Asked again right before going on, for a run that began meanwhile |
| The app or this computer dies | On the next connection, `run::Cleanup` does 2 and 3 from the record. One that was checked and only lacked opening can be opened |
| Another computer | The explorer shows an alert icon on names with `_datos_reales_` or `_foto_real_` and 8 hex digits |

The record **stays** when the server is another one, when something can't be known, or when looking fails: not seeing a database isn't proof that it is gone.

Not found: one whose mark can't be read and that has neither its name nor its number, as one renamed before its number was recorded, or attached again, and then taken offline.

Rejected: a SQL Agent job that drops it later. It's something installed, Express has no Agent, and it would drop a database without anyone looking.

Query Store is turned off in the new one, and stays so: it is listed.

**The new one while filling** has the same mark and `RESTRICTED_USER`: nobody takes an unfinished one for ready. Passing the check opens it (`MULTI_USER`) and removes the mark.

**Production.** The mark of the connection asks for the box as drawn. For a live database in production it adds that the snapshot makes each page's first change slower while it exists.

**A live source** is read from a database snapshot: all tables at the same moment, without version store or locks, and nothing is written in the source. It keeps the old values while the source changes, which stays `ONLINE` [E14]. Every edition has it from 2016 SP1, before that Enterprise [K]. If the edition doesn't have it, or there are memory-optimized or FILESTREAM filegroups, it says to use a `.bak` instead, before making anything. Rejected: `SNAPSHOT` isolation (one transaction of hours, and it has to be on in the source), reading table by table without it (customers and invoices of different moments), and taking a backup by ourselves (another file with real data). If a security policy filters rows in the source, it refuses: rows would be missing. In a restored copy it turns it off.

**What backup.** Asked with `LABELONLY`, `HEADERONLY` and `FILELISTONLY`, and refused before making anything (`run::Reject`): not a full one; cut or damaged; of a newer server (`DatabaseVersion` over the one of `master`); split in several files (`FamilyCount`); encrypted, or of a database with TDE, when this server lacks the certificate. With several in the file, the person chooses. The password of an old one isn't asked for: the server refuses it.

**Permissions.** Experiment 9 wasn't allowed: it needed a login of its own. So it **isn't known** whether a `dbcreator` that isn't `sysadmin` can enter the database it restored, mark it, change its options and drop it. By documentation yes, being its owner, but the owner inside comes from the backup. The app doesn't assume it, nor asks for `sysadmin` beforehand. It asks the server:

- Before restoring, `HAS_PERMS_BY_NAME(NULL, NULL, 'CREATE ANY DATABASE')`. If it isn't 1, it says so and doesn't start.
- The mark goes in the restore's own batch, so its answer says that the login could enter. Then, before reading any column, that it is `db_owner` there (`IS_MEMBER`). If not, it says so and what is there. `RESTORE` leaves the login as the owner in `sys.databases`, which is what `DROP` asks for [K].
- `VIEW SERVER STATE` only adds the space and the restore's progress. Without it, they aren't shown.

---

## 6. Size, time, progress

- One transaction per table. With `SIMPLE`, `TABLOCK` and an empty table it is minimally logged; documented for heaps; into an empty clustered index, 5,000 rows wrote 8.6 KB of log, 69 KB without `TABLOCK` [E6]. In batches the second would already be fully logged, and there would be half tables to understand. The price: cancelling a large table takes as long as undoing it.
- The log of the new one grows with its largest index, not with the whole.
- Two connections: one works, the other asks. Progress of the restore as today (`progress_query`). Of the filling, **only the finished tables**, the name of the one in course and the time: asking for its rows so far waits until it ends (1222) [E7]. Remaining time appears after tables with 5% of the rows are done, from the real speed.
- Tables go from smallest to largest, so an error of structure shows early. Columns with the longest lists decide the cost: 200,000 distinct values, 24 s.
- Not measured: the test server only takes databases of 8 MB. Expected: up to 50 GB and 50 million rows within an hour or two. Above 100 GB, or 20 million distinct values in a kind, it warns and lets it go on. The first real use is the real measure.
- A statement isn't limited in time. The driver gives up after 10,000 statements without an answer in a batch: the rounds are a few hundred [K].

---

## What the screens have to change

The drawing was approved; these differences come from the above. The person said yes to the first and to phones with 0; the others are to be shown with the screens.

1. **The search of originals in what stays as is goes before Review**, with its progress. In the drawing it was at the end, with **Vaciar la columna** there. By then the new database has those values in its files and log, and an `UPDATE` doesn't take them out (section 1). In "Listo" there is no longer anything to review.
2. The script says "tabla de equivalencias", not "la clave": there is no key and no `[anon]` functions. In "Falló a medias", the reason to start from the first table changes too: a half-filled database can't be proved right.
3. From a live database: "Se lee de una foto de este momento, que se borra al terminar", instead of "Hazlo cuando nadie la esté cambiando". Two temporary ones then.
4. "Administradores y dueños de la base" for who can open the copy.
5. "Dirección reservada" → an invented address.
6. "No se copia" has more lines, and tables that don't come are said already in Columns.

As built, more differences from the drawing:

- All the columns are in one list. "Sin decidir", "Se cambian" and "Quedan igual" are filters of it, without a button to confirm each. "No se copia" is another list beside them, where each thing that reaches out can be brought in. The review shows it too, and takes there.
- Each kind of finding has to be marked as read in the review, or its columns decided again. `Run::begin` takes the marked ones, and refuses if one is missing.
- Of the table in course only the time is told, without its rows.
- A cut run has one **Borrar** for all that is proved to be its own, and "Dejarlo para otro día". The server's words are shown as they came.
- The report is saved as text. There is no "Vaciar la columna" at the end.
- There is no "Abrir en el editor": the script is only read in the page.

What it must always say: the three limits already drawn (people recognized by amounts, dates or city; modules as they are; columns left as is), and:

- Mientras exista, la copia temporal tiene los datos reales. Si la app se cierra de golpe, queda en el servidor.
- Los números inventados pueden no pasar una validación de dígito verificador.
- Las fechas quedan cerca de las reales: la edad casi no cambia.
- El disco y `tempdb` no se borran a fondo.
- La base original y sus copias de seguridad siguen teniendo todo.

## 7. Building it

Each is a commit with its tests. All are done but running `real_anonymize` (6) and the release notes. `print_a_run` prints a whole run over an invented source, to run by hand.

1. **`table_script`, `dump`:** clustered apart, other keys and indexes after, the data step. Tests: today's scripts don't change; the order with a foreign key cycle; each thing of section 1's table is listed.
2. **`anonymize/classify`:** names, shapes, thresholds, groups by foreign key. Tests: a case per row of the tables of section 3; abbreviations; chains, cycles, composites; always undecided.
3. **`anonymize/words`, `anonymize/rules`:** lists and the SQL of each kind. Tests: no form passes its room; no repeated words nor well-known people; which rule each type takes, with unique and `NOT NULL`.
4. **`anonymize/script`:** lists, projection, checks before, filling, check after. Tests: it refuses with an undecided column; every column appears; none has the real value as its alternative; names with `]` and `'`; 2012's syntax only (no `STRING_AGG`, `TRANSLATE`, `SESSION_CONTEXT`, `DROP … IF EXISTS`).
5. **`anonymize/run`:** the steps as a machine like `Dump`, the local record, mark, proof and `DROP`, cleaning after each cut. Tests, with a server made of answers: each way to cut it at each step, and a second cut while it cleans; without proof there is no `DROP`; what isn't of the run is never touched. `print_the_questions` prints what it asks besides its script, to run by hand.
6. **Real server, `real_anonymize` (`--ignored`), before the screens:** see below. An independent reviewer runs it.
7. **Screens 1 and 2**, with the restore and the sample.
8. **Screens 3 to 5**, with failure, cancel, report.
9. **What was left behind:** on connecting, explorer, closing the app.
10. **A live source**, with its snapshot.
11. Documents: `architecture.md`, `integrations.md`, `security.md`, `README.md`, and the release notes.

---

## Experiments

Done on SQL Server 2022, with databases of 8 MB and invented data, removed afterwards. All but 9.

| | Asked | Seen |
| --- | --- | --- |
| 1 | Is `CRYPT_GEN_RANDOM` different in each row of an `UPDATE`? | 20,000 of 20,000 |
| 2 | The whole rule of numbers: `0801-1985-…`, with and without dashes or zeros, `001` and `1`, letters in both cases, signs, 40 digits | As expected. 200,000 different identities: 24 s, one round, none repeated, real or of another length. The lists took some 400 MB |
| 3 | Does `BIN2` ignore spaces at the end? Are blanks empty? `'001' = 1`? Does an `INSERT` cut? | Yes, yes, yes. It fails (2628) instead of cutting |
| 4 | What identifies a restored copy, and what protects an existing one | The mark does. A restore without `REPLACE` **overwrote** one in `SIMPLE` of the same family; 3159 in `FULL` with its log unsaved; 3154 from another family. One left `RESTORING` is dropped, files included |
| 5 | Do the triggers of the restored one fire? | Yes, until `DISABLE TRIGGER ALL ON DATABASE`, which doesn't fire them |
| 6 | Log of filling 5,000 rows | 8.6 KB with `TABLOCK`, 69 KB without |
| 7 | Rows so far of an `INSERT` in course, from outside | It waits (1222) |
| 8 | Which errors quote values? | 2628, 245, 2627. Not 547 |
| 9 | What a `dbcreator` can do | **Not done**: no login allowed. See Permissions |
| 10 | Is a real name left in the bytes? | Changed in place, yes, in its backup. In the new database, no: backup, `.mdf` and `.ldf` |
| 11 | In the plan cache or Query Store? | No plan of ours was left to look at. Query Store on by default, none of our statements |
| 12 | Names in a text by pairs of words; a check run over the projection | Found the two rows it had to, and counted 4,997 broken |
| 13 | Identity, `rowversion`, computed, temporal | Kept or made again as section 1 says; the next identity follows |
| 14 | Reading from a snapshot while the source changes | The old values; the source stays `ONLINE`. It refuses `RESTRICTED_USER` (5093) |

That server's default backup folder didn't exist (OS error 3): a form that suggests it has to survive that.

### What `real_anonymize` does

It is in the app crate, since it needs the driver, and is written with the first screen. It uses the driver, the record's file and `run::Run` as the screens will, and answers the waits by itself. Its server comes from the same variables as `real_attach`.

1. **Refuses to start** if there is any database whose name starts with `osdy_e_`, or any file of its own in the backup folder. Everything it makes starts so, and it only drops what it made, by number and date.
2. **Makes the source** of `print_a_run`, and backs it up to `<BACKUP>osdy_e_src.bak`.
3. **From the `.bak`**, whole. Here the structure, the columns and the samples are what the server says, not written by hand:
   - each column of the source is classified as the test expects, one by one;
   - what was found, with its counts, is the header of `print_a_run`;
   - `Report` says each rule and by whom, and what wasn't copied;
   - the marks: 0 in every text column but the ones that stay, and 0 in the bytes of the new one's `.mdf`, `.ldf` and uncompressed backup, in both encodings. In the source's backup they are there: if they weren't, the search would prove nothing;
   - `DBCC CHECKDB` of the new one is clean;
   - no temporary one is left and the record's file is gone.
4. **From the live source**, the same, while another connection changes a row after the snapshot: the new one has the old value, and the source the changed one.
5. **Cuts.** A new run for each, in both ways, stopped by `Driver::cancel` while the batch runs, and by closing the connection: restoring, making the lists, filling, creating the indexes, checking, dropping, opening. After each: what the run says remains is what `sys.databases` has; cleaning leaves only the source; and for the ones left, a `Cleanup` from the record's file does.
6. **Retries** once after a cut while filling: the result passes 3.
7. **Refusals**, each with nothing made: a differential backup, one split in two files, the new name taken, and a file that isn't a backup.
8. **Another's.** A database `osdy_e_datos_reales_00000000` with another run's mark is still there at the end, after all the cleanings. And a temporary one renamed while its run is cut is found and dropped from the record; with another database made under its name, that one is told as another's and is never dropped, its access (`RESTRICTED_USER`) is the same and the session in it goes on.
9. **Measures:** the time of each phase, the bytes of the lists, and the log of the new one.
10. **Cleans**, also when something failed: its databases by proof, and the files it wrote. It ends by listing what starts with `osdy_e_`: nothing.

Not covered: a login that isn't `sysadmin` (experiment 9), TDE and encrypted backups, SQL Server before 2022, and large databases.

### What `real_anonymize` uses again

`<DATA>` and `<BACKUP>` are the server's folders with their final separator. Names start with `osdy_e_`; if one exists, it stops.

Looking for a mark in the bytes (10), of a backup without compression:

```sql
BACKUP DATABASE osdy_e_new TO DISK = N'<BACKUP>osdy_e_new.bak' WITH COPY_ONLY, NO_COMPRESSION, INIT;
SELECT CHARINDEX(CONVERT(varbinary(40), N'OSDYMARCA'), b.BulkColumn) AS utf16,
       CHARINDEX(CONVERT(varbinary(40), 'OSDYMARCA'), b.BulkColumn) AS ascii_
FROM OPENROWSET(BULK N'<BACKUP>osdy_e_new.bak', SINGLE_BLOB) AS b;
```

The same over the `.mdf` and the `.ldf`, with the database `OFFLINE`.

Names inside a text (12), with `real_names (v)` and the texts of `dbo.e12 (Id, Titulo)`:

```sql
WITH texts AS (SELECT 0 AS id, v AS t, 1 AS is_name FROM real_names
          UNION ALL SELECT Id, LEFT(Titulo, 400), 0 FROM dbo.e12 WHERE Titulo LIKE N'%_ _%'),
clean AS (SELECT id, is_name, t AS whole, N' ' + REPLACE(REPLACE(REPLACE(REPLACE(t, N',', N' '), N'.', N' '), N';', N' '), N':', N' ') + N' ' AS t FROM texts),
words AS (SELECT c.id, c.is_name, c.whole, n.i,
                 SUBSTRING(c.t, n.i + 1, CHARINDEX(N' ', c.t, n.i + 1) - n.i - 1) COLLATE Modern_Spanish_CI_AI AS word
          FROM clean AS c JOIN osdy_anon.n AS n ON n.i < DATALENGTH(c.t) / 2
          WHERE SUBSTRING(c.t, n.i, 1) = N' ' AND SUBSTRING(c.t, n.i + 1, 1) <> N' '),
pairs AS (SELECT id, is_name, word AS a, LEAD(word) OVER (PARTITION BY is_name, id, whole ORDER BY i) AS b FROM words)
SELECT DISTINCT t.id FROM pairs AS t JOIN pairs AS r ON r.is_name = 1 AND r.a = t.a AND r.b = t.b
WHERE t.is_name = 0 AND LEN(t.a) >= 3 AND LEN(t.b) >= 3;
```

The totals of a list (2). A subquery can't go inside `SUM`, hence the `OUTER APPLY`:

```sql
SELECT COUNT(*) AS all_, COUNT(fresh) AS with_fresh, COUNT(DISTINCT fresh) AS different,
       SUM(CASE WHEN LEN(fresh) <> LEN(original) THEN 1 ELSE 0 END) AS other_length,
       SUM(CASE WHEN fresh = original AND how <> 2 THEN 1 ELSE 0 END) AS the_same,
       SUM(CASE WHEN how = 0 AND r.x = 1 THEN 1 ELSE 0 END) AS real_ones
FROM osdy_anon.number AS m
OUTER APPLY (SELECT 1 AS x FROM osdy_anon.number AS o WHERE o.original = m.fresh) AS r;
```

The first three equal (kept ones included) and the last three 0.

---

## What remains risky

- **A column the person leaves as is by mistake** is the likeliest leak. Classifying, searching, and asking again in the review for the ones that look personal make it less likely; nothing makes it impossible.
- **Recognizing someone by the rest**: the largest debt, the only customer in a town, how many invoices. The invented name doesn't hide it.
- **The temporary copy** has everything for as long as the person decides, with other administrators able to read it, and outlives a crash of the app.
- **Names inside texts** are found by pairs of words: one surname alone isn't. Nor what is past the first 398 characters, in tables beyond 1 million rows out of the sample, or written in pieces.
- **What the person includes** of what reaches out can read or write the original.
- **Time and space** on large databases, not measured.
- **Permissions** of a login that isn't `sysadmin`, not tried.
- **A birth date under another name** (`Fecha1`) stays: its values look like any other date's. So does a name in under a third of a column's rows, which the search before creating is for.
- **SQL Server 2012 to 2019** aren't tested: the syntax is theirs by documentation.
- **Things of SQL Server this document doesn't name:** they don't come over, but the list of what is missing can lack them.

## Consequences

- **Good:** nobody can undo the change, not even us: there is no key, and the lists go with the temporary copy.
- **Good:** in the columns with a rule, a failure leaves a `NULL`, never the real value.
- **Good:** problems show before the new database exists.
- **Bad:** each table with changed columns is read twice, and the lists take space.
- **Bad:** the result isn't an exact copy of the structure. It serves to develop, not to measure performance.
- **Bad:** two runs give different people: a test written against one doesn't serve for the other.
