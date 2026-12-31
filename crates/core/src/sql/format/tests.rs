
use super::*;

/// Formats to exactly `after`, which is already formatted.
#[track_caller]
fn check(before: &str, after: &str) {
    let formatted = format(before);
    assert_eq!(
        formatted.as_deref(),
        Some(after),
        "\n{}",
        formatted.as_deref().unwrap_or("None")
    );
    assert_eq!(format(after).as_deref(), Some(after), "twice");
}

#[test]
fn a_short_select_stays_on_one_line() {
    for (before, after) in [
        ("select 1", "SELECT 1"),
        ("select  *\nfrom clientes", "SELECT * FROM clientes"),
        (
            "select count( * )from [t] where Name='x'",
            "SELECT count(*) FROM [t] WHERE Name = 'x'",
        ),
    ] {
        check(before, after);
    }
}

#[test]
fn clauses_and_conditions_have_their_lines() {
    check(
        "select c.id,c.name as [from], sum(o.total) total from dbo.clientes c \
             left outer join ordenes o with(nolock) on o.cliente_id=c.id and o.x>=-1 \
             cross apply f(c.id) z \
             where c.id between 1 and 5 and (c.a=1 or c.b=2) or c.d is not null \
             group by c.id,c.name having sum(o.total)>10 order by c.name desc \
             offset 5 rows fetch next 10 rows only option (recompile)",
        "SELECT
    c.id,
    c.name AS [from],
    sum(o.total) total
FROM dbo.clientes c
LEFT OUTER JOIN ordenes o WITH (nolock) ON o.cliente_id = c.id
    AND o.x >= -1
CROSS APPLY f(c.id) z
WHERE c.id BETWEEN 1 AND 5
    AND (c.a = 1 OR c.b = 2)
    OR c.d IS NOT NULL
GROUP BY c.id, c.name
HAVING sum(o.total) > 10
ORDER BY c.name DESC
OFFSET 5 ROWS FETCH NEXT 10 ROWS ONLY
OPTION (recompile)",
    );
    check(
        "select distinct top (5) a, b into #t from c union all select 1, 2",
        "SELECT DISTINCT TOP (5)
    a,
    b
INTO #t
FROM c
UNION ALL
SELECT
    1,
    2",
    );
}

#[test]
fn subqueries_and_ctes_are_indented_inside_their_parentheses() {
    check(
        ";with a as (select 1 x), b(y, z) as (select x, 2 from a) \
             select * from b where exists(select 1 from a where a.x = b.y) \
             and y in (select x from a where x > 1 and x < 5)",
        ";WITH a AS (
    SELECT 1 x
),
b(y, z) AS (
    SELECT
        x,
        2
    FROM a
)
SELECT *
FROM b
WHERE EXISTS (SELECT 1 FROM a WHERE a.x = b.y)
    AND y IN (
        SELECT x
        FROM a
        WHERE x > 1
            AND x < 5
    )",
    );
}

#[test]
fn case_is_broken_when_it_is_long() {
    check(
        "select case when a=1 then 'b' else 'c' end x, case kind when 1 then 'the first one' \
             when 2 then 'the second one' else 'another' end as y from t",
        "SELECT
    CASE WHEN a = 1 THEN 'b' ELSE 'c' END x,
    CASE kind
        WHEN 1 THEN 'the first one'
        WHEN 2 THEN 'the second one'
        ELSE 'another'
    END AS y
FROM t",
    );
}

#[test]
fn writes_have_their_lists() {
    check(
        "insert into t(a,b) values(1,N'x') insert t values (1,2),(3,4)",
        "INSERT INTO t (a, b)
VALUES (1, N'x')
INSERT t
VALUES
    (1, 2),
    (3, 4)",
    );
    check(
        "insert into t(a,b) output inserted.id select a,b from c;\
             update t set a=1 where id=2;update t set a+=1,b=default from t join c on c.i=t.i;\
             delete from t where a=1 and b=2",
        "INSERT INTO t (a, b)
OUTPUT inserted.id
SELECT
    a,
    b
FROM c;
UPDATE t
SET a = 1
WHERE id = 2;
UPDATE t
SET
    a += 1,
    b = DEFAULT
FROM t
JOIN c ON c.i = t.i;
DELETE FROM t
WHERE a = 1
    AND b = 2",
    );
    check(
        "merge into t as d using s on s.i=d.i when matched and d.a<>s.a then update set a=s.a,b=2 \
             when not matched by target then insert(i,a) values(s.i,s.a) \
             when not matched by source then delete output $action;",
        "MERGE INTO t AS d
USING s ON s.i = d.i
WHEN MATCHED AND d.a <> s.a THEN
    UPDATE SET
        a = s.a,
        b = 2
WHEN NOT MATCHED BY TARGET THEN
    INSERT (i, a)
    VALUES (s.i, s.a)
WHEN NOT MATCHED BY SOURCE THEN
    DELETE
OUTPUT $action;",
    );
}

#[test]
fn blocks_are_indented() {
    check(
        "create or alter procedure dbo.p @a int=1,@b varchar(10) output as set nocount on \
             begin try if @a=1 begin select 1 end else if @a=2 select 2 else begin print 'x' end \
             while @a<5 set @a+=1 begin tran commit end try begin catch throw; end catch return 0",
        "CREATE OR ALTER PROCEDURE dbo.p
    @a int = 1,
    @b varchar(10) output
AS
SET NOCOUNT ON
BEGIN TRY
    IF @a = 1
    BEGIN
        SELECT 1
    END
    ELSE IF @a = 2
        SELECT 2
    ELSE
    BEGIN
        PRINT 'x'
    END
    WHILE @a < 5
        SET @a += 1
    BEGIN TRAN
    COMMIT
END TRY
BEGIN CATCH
    THROW;
END CATCH
RETURN 0",
    );
}

#[test]
fn a_new_tables_columns_have_a_line_each() {
    check(
        "create table dbo.t(id int identity(1,1) not null primary key,b decimal(10,2) \
             default (0),constraint u unique(b,id)) on [primary]",
        "CREATE TABLE dbo.t (
    id int IDENTITY(1, 1) NOT NULL PRIMARY KEY,
    b decimal(10,2) DEFAULT (0),
    CONSTRAINT u UNIQUE (b, id)
) ON [primary]"
            .replace("(10,2)", "(10, 2)")
            .as_str(),
    );
}

#[test]
fn comments_stay_and_swallow_nothing() {
    check(
        "-- top\nselect a, -- first\n b -- second\n ,c /* third */ from t -- end\n\n\n/* two\n   lines */\n\
             begin\nselect 1 -- one\n;\n -- last\nend\n-- bye",
        "-- top
SELECT
    a, -- first
    b -- second
    , c /* third */
FROM t -- end

/* two
   lines */
BEGIN
    SELECT 1 -- one
    ;
    -- last
END
-- bye",
    );
    check(
        "select * from t where a = 1 -- and b = 2\n and c = f( -- x\n 3)",
        "SELECT *
FROM t
WHERE a = 1 -- and b = 2
    AND c = f( -- x
        3)",
    );
}

#[test]
fn half_a_statement_is_still_read() {
    check("select top", "SELECT TOP");
    check("-- c\nend", "-- c\nEND");
    // A comment counts the same on either side of a line's end.
    check(
        "select a.b\n/* a comment as long as a line, or nearly */ + 1 from t where b = 1",
        "SELECT a.b /* a comment as long as a line, or nearly */ + 1 FROM t WHERE b = 1",
    );
}

#[test]
fn go_and_blank_lines_are_kept() {
    check(
        "\n\nuse  a\ngo\n\n\n\nselect 1\n\n\n\nselect 2\nGo 5 -- five\nselect 3\n\nGO\n",
        "USE a\ngo\n\nSELECT 1\n\nSELECT 2\nGo 5 -- five\nSELECT 3\n\nGO\n",
    );
    check(
        "select 1\r\ngo\r\nselect a,b\r\n",
        "SELECT 1\r\ngo\r\nSELECT\r\n    a,\r\n    b\r\n",
    );
    for script in ["", "  \n", "GO", "-- x"] {
        assert_eq!(format(script).as_deref(), Some(script), "{script:?}");
    }
}

#[test]
fn a_selection_keeps_its_first_indentation() {
    check(
        "    select a,b\nfrom t\n",
        "    SELECT\n        a,\n        b\n    FROM t\n",
    );
    check("\twhere a=1 and b=2", "\tWHERE a = 1\n\t    AND b = 2");
}

#[test]
fn what_cannot_be_read_safely_is_left_alone() {
    for script in [
        "select 'a",
        "select [a",
        "select \"a",
        "select 1 /* a /* b */",
        "select (1",
        "select 1)",
        "select 1 -- a\rselect 2",
    ] {
        assert_eq!(format(script), None, "{script}");
    }
}

#[test]
fn a_name_called_go_never_becomes_a_separator() {
    let script = "select 1 as x, 2\n go from t";
    if let Some(after) = format(script) {
        assert_eq!(crate::sql::batches::split(&after).len(), 1);
    }
    assert_eq!(format("select a, b, go from t"), None);
}

#[test]
fn a_change_of_anything_else_is_noticed() {
    for (before, after, same) in [
        ("select a", "SELECT  a", true),
        ("select a -- x ", "SELECT a -- x", true),
        ("select a", "SELECT A", false),
        ("select N'a'", "select N 'a'", false),
        ("select a -- x", "select a", false),
        ("select a -- x", "select -- x\na", false),
        ("select 1.5", "select 1 .5", false),
        ("select a<>b", "select a< >b", false),
        ("select 'a  b'", "select 'a b'", false),
        ("select 1\nGO 2", "select 1\nGO 3", false),
        ("select 1 GO", "select 1\nGO", false),
    ] {
        assert_eq!(same_script(before, after), same, "{before} / {after}");
    }
}

#[test]
fn names_keep_their_case_and_signs_their_meaning() {
    check(
        "select t.Order_, x.value('(/a)[1]', 'int'), geography::Point(1,2,3), - -1, a- -1, a-1, \
             1.5e-3, .5, $1.50, ~a, 'a'+'b', db..t, Rows, dbo.Select_ from t",
        "SELECT
    t.Order_,
    x.value('(/a)[1]', 'int'),
    geography::Point(1, 2, 3),
    - -1,
    a - -1,
    a - 1,
    1.5e-3,
    .5,
    $1.50,
    ~a,
    'a' + 'b',
    db..t,
    Rows,
    dbo.Select_
FROM t",
    );
}

#[test]
fn a_name_spelled_like_an_unreserved_word_keeps_its_case() {
    for script in [
        "SELECT 1 FROM t WHERE NOT matched = 1",
        "SELECT CASE WHEN matched THEN 1 END try",
        "SELECT 1 FROM t WHERE rows BETWEEN 1 AND 5",
        "SELECT json path FROM t",
        "SELECT rows only FROM t",
        "WITH ties AS (\n    SELECT 1 x\n)\nSELECT *\nFROM ties",
        "UPDATE output\nSET output = 1\nWHERE nocount = 2",
        "SELECT *\nFROM t\nORDER BY a + offset, offset",
        "GRANT SELECT ON t TO public",
    ] {
        check(script, script);
    }
    check("select {fn now()} x", "SELECT {fn now()} x");
}

/// Everyday scripts: formatting changes nothing but white space and case,
/// and a second time changes nothing at all.
#[test]
fn real_scripts_survive() {
    let scripts = [
        "CREATE PROC dbo.x (@a INT, @b NVARCHAR(MAX) = N'ñ''s' OUT) WITH RECOMPILE, EXECUTE AS OWNER AS\nBEGIN\nSET NOCOUNT, XACT_ABORT ON;\nDECLARE @t TABLE (id INT PRIMARY KEY, n XML);\nINSERT @t EXEC dbo.y @a, @b = @b OUTPUT;\nIF @@ROWCOUNT = 0 OR @a IS NULL RETURN -1;\nEND",
        "MERGE dbo.a WITH (HOLDLOCK) AS t USING (SELECT id, n FROM #s WHERE x = 1) AS s (id, n) ON t.id = s.id AND t.k = 'x' WHEN MATCHED THEN UPDATE SET t.n = s.n WHEN NOT MATCHED THEN INSERT (id, n) VALUES (s.id, s.n) OUTPUT $action, inserted.*, deleted.id INTO @log OPTION (LOOP JOIN, MAXDOP 1);",
        "SELECT [ene], [feb] FROM (SELECT mes, total FROM v) src PIVOT (SUM(total) FOR mes IN ([ene], [feb])) AS p UNPIVOT (v FOR m IN (a, b)) u",
        "SELECT ROW_NUMBER() OVER (PARTITION BY a, b ORDER BY c DESC) rn, SUM(x) OVER (ORDER BY d ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW), STRING_AGG(n, ',') WITHIN GROUP (ORDER BY n) FROM t AS [Mi Tabla] ORDER BY 1 OFFSET @p ROWS FETCH NEXT 5 ROWS ONLY",
        "SELECT \"Order ID\", [a]]b] FROM \"Order Details\" WHERE [x y] <> N'日本語' /* a /* nested */ b */ AND z != 0x1F OPTION (USE HINT ('RECOMPILE'), HASH JOIN)",
        "again:\nIF @x > 3 GOTO done\nSET @x = @x + 1\nGOTO again\ndone: PRINT 'fin'",
        "SELECT x.n.value('(@id)[1]', 'int'), d.c.query('for $a in /b return $a') FROM @x.nodes('/r/i') AS x(n) FOR XML PATH('i'), ROOT('r'), TYPE",
        "CREATE TABLE #t (id INT IDENTITY, a AS (b * 2) PERSISTED, b INT NOT NULL REFERENCES dbo.c (id) ON DELETE CASCADE ON UPDATE SET NULL, INDEX ix (a, b)) WITH (DATA_COMPRESSION = PAGE);\nDROP TABLE IF EXISTS #t, #u",
        "DECLARE @sql NVARCHAR(MAX) = N'SELECT *\n  FROM ' + QUOTENAME(@t) + N' WHERE a = @a';\nEXEC sp_executesql @sql, N'@a int', @a = 1;\nEXEC (@sql) AT [srv]",
        "DECLARE c CURSOR LOCAL FAST_FORWARD FOR SELECT a, b FROM t WHERE c = 1 ORDER BY a;\nOPEN c;\nFETCH NEXT FROM c INTO @a, @b;\nWHILE @@FETCH_STATUS = 0\nBEGIN\n FETCH NEXT FROM c INTO @a, @b\nEND\nCLOSE c DEALLOCATE c",
        "CREATE TRIGGER tr ON dbo.t AFTER INSERT, UPDATE AS IF UPDATE(a) OR UPDATE (b) BEGIN UPDATE t SET a = i.a FROM t INNER HASH JOIN inserted i ON i.id = t.id END",
        "CREATE FUNCTION dbo.f (@a INT) RETURNS TABLE WITH SCHEMABINDING AS RETURN (SELECT a FROM dbo.t WHERE b = @a)\nGO\nCREATE FUNCTION g() RETURNS INT AS BEGIN RETURN (SELECT MAX(a) FROM t) + 1 END",
        "ALTER TABLE t ADD c INT NULL, d INT; ALTER TABLE t ALTER COLUMN c BIGINT; ALTER TABLE t DROP COLUMN d; ALTER TABLE t WITH NOCHECK ADD CONSTRAINT k CHECK (c > 0); ALTER DATABASE x SET SINGLE_USER WITH ROLLBACK IMMEDIATE",
        "GRANT SELECT, INSERT, UPDATE ON dbo.t TO public WITH GRANT OPTION; DENY EXECUTE ON p TO [a\\b]; REVOKE ALTER ON t FROM x",
        "WITH XMLNAMESPACES ('urn:x' AS n), r AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM r WHERE i < 10) SELECT * FROM r OPTION (MAXRECURSION 0)",
        "CREATE NONCLUSTERED INDEX ix ON dbo.t (a ASC, b DESC) INCLUDE (c) WHERE a IS NOT NULL WITH (ONLINE = ON, FILLFACTOR = 90) ON [PRIMARY]",
        "BEGIN TRY BEGIN TRANSACTION; UPDATE t SET a = CASE WHEN b = 1 THEN (SELECT TOP 1 c FROM d ORDER BY e) WHEN b = 2 THEN 0 ELSE a END; COMMIT TRANSACTION; END TRY BEGIN CATCH IF XACT_STATE() <> 0 ROLLBACK; ;THROW 50000, N'x', 1; END CATCH",
        "SELECT * FROM a, b CROSS JOIN c FULL OUTER JOIN (d JOIN e ON d.i = e.i) ON a.i = d.i WHERE a.i NOT IN (1, 2, 3) AND a.t LIKE '%[_]%' ESCAPE '\\' AND NOT EXISTS (SELECT * FROM z EXCEPT SELECT * FROM y)",
        "SELECT IIF(a > b, a, b), CAST(x AS DECIMAL(18, 4)), CONVERT(VARCHAR(10), GETDATE(), 112), COALESCE((SELECT TOP (1) q FROM w WHERE w.i = t.i AND w.j = 2 ORDER BY q), 0), a & b | c ^ ~d, a % 2, {fn NOW()} FROM t FOR JSON AUTO, WITHOUT_ARRAY_WRAPPER",
        "IF NOT EXISTS (SELECT 1 FROM sys.objects WHERE name = 'x' AND type = 'U') CREATE TABLE x (i INT) ELSE PRINT 'ya' ;\nWAITFOR DELAY '00:00:01'; DBCC CHECKDB (N'x') WITH NO_INFOMSGS; RAISERROR ('%d', 16, 1, @a) WITH NOWAIT",
        "BULK INSERT t FROM 'c:\\a.csv' WITH (FIELDTERMINATOR = ',', FIRSTROW = 2); BACKUP DATABASE x TO DISK = N'x.bak' WITH INIT, STATS = 10",
        "SELECT * FROM OPENJSON(@j, '$.a') WITH (id INT '$.id', n NVARCHAR(50) '$.n') j LEFT JOIN OPENROWSET(BULK N'x', SINGLE_CLOB) AS b ON 1=1 -- fin\nWHERE a IS NOT DISTINCT FROM b",
        "SELECT /* a */ a /* b */ , /* c */ b\n-- d\nFROM /* e */ t -- f\n-- g\nWHERE ( -- h\n a = 1 /* i\n j */ ) -- k\n",
        "INSERT INTO t DEFAULT VALUES; INSERT INTO t (a) SELECT v.a FROM (VALUES (1), (2)) v (a); DELETE TOP (10) t OUTPUT deleted.* FROM t JOIN u ON u.i = t.i; TRUNCATE TABLE t; UPDATE STATISTICS t; SET IDENTITY_INSERT t ON\nDELETE t",
        "SELECT a FROM t WHERE b = (SELECT MAX(b) FROM t t2 WHERE t2.a = t.a AND (t2.c = 1 OR (t2.d = 'un texto bastante largo' AND t2.e = 'otro texto bastante largo')))",
        "SELECT CASE a WHEN 1 THEN CASE WHEN b = 2 THEN 'una cosa muy larga' ELSE 'otra cosa muy larga' END ELSE 'ninguna de las dos cosas' END",
    ];
    for script in scripts {
        for script in [script.to_owned(), script.replace('\n', "\r\n")] {
            let Some(once) = format(&script) else {
                panic!("not formatted: {script}")
            };
            assert!(same_script(&script, &once), "{script}\n---\n{once}");
            assert_eq!(format(&once).as_deref(), Some(once.as_str()), "{script}");
            assert!(!once.lines().any(|line| line.ends_with(' ')), "{once}");
        }
    }
}

#[test]
fn deep_nesting_does_not_overflow() {
    let deep = |n: usize| format!("select {}1{}", "(".repeat(n), ")".repeat(n));
    assert!(format(&deep(50)).is_some());
    assert_eq!(format(&deep(100_000)), None);
}
