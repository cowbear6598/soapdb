//! Runs against a real SQL Server when SOAPDB_TEST_HOST is set, e.g.
//! SOAPDB_TEST_HOST=localhost SOAPDB_TEST_PORT=14330 SOAPDB_TEST_PASSWORD=… cargo test --test live

use std::collections::BTreeMap;
use std::time::Duration;

use soapdb_core::edit::{self, Change, PageRequest};
use soapdb_core::meta::{self, ObjectKind, TableRef};
use soapdb_core::{CancellationToken, Encryption, Error, Profile, Session};
use soapdb_core::{compare, connstr, console};

fn profile() -> Option<(Profile, String)> {
    let host = std::env::var("SOAPDB_TEST_HOST").ok()?;
    let p = Profile {
        id: "t".into(),
        name: "test".into(),
        host,
        port: std::env::var("SOAPDB_TEST_PORT").ok().map(|p| p.parse().unwrap()),
        user: std::env::var("SOAPDB_TEST_USER").unwrap_or("sa".into()),
        database: None,
        encryption: Encryption::On,
        trust_server_certificate: true,
        save_password: false,
        color: None,
    };
    Some((p, std::env::var("SOAPDB_TEST_PASSWORD").expect("SOAPDB_TEST_PASSWORD")))
}

async fn session(db: Option<&str>) -> Option<Session> {
    let (p, pw) = profile()?;
    Some(Session::connect(&p, &pw, db).await.expect("connect"))
}

async fn exec(s: &mut Session, sql: &str) -> soapdb_core::session::BatchOutput {
    let (out, err) = s.run(sql, 1000, &CancellationToken::new()).await;
    if let Some(e) = err {
        panic!("{sql}: {e}");
    }
    out
}

/// Leaves the session in the new, empty database.
async fn fresh_database(s: &mut Session, db: &str) {
    exec(
        s,
        &format!("IF DB_ID('{db}') IS NOT NULL BEGIN ALTER DATABASE {db} SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE {db} END"),
    )
    .await;
    exec(s, &format!("CREATE DATABASE {db}")).await;
    s.use_database(db).await.unwrap();
}

const TYPES: &str = "
CREATE TABLE dbo.types (
  id int IDENTITY PRIMARY KEY,
  i bigint, t tinyint, b bit, d decimal(18,4), m money, f float, r real,
  s nvarchar(50), v varchar(20), c char(3), g uniqueidentifier, bin varbinary(16),
  dt datetime, sdt smalldatetime, dt2 datetime2(7), dt2_3 datetime2(3), da date, tm time(7), dto datetimeoffset(7),
  x xml, geo geography, rv rowversion, calc AS (i * 2)
)";

#[tokio::test]
async fn end_to_end() {
    let Some(mut s) = session(None).await else { return };
    fresh_database(&mut s, "soapdb_test").await;
    assert_eq!(s.info().await.unwrap().database, "soapdb_test");
    exec(&mut s, TYPES).await;
    exec(&mut s, "CREATE VIEW dbo.v_types AS SELECT id FROM dbo.types").await;
    exec(&mut s, "CREATE TABLE dbo.nokey (a int, b nvarchar(10))").await;
    exec(
        &mut s,
        "INSERT dbo.types (i, t, b, d, m, f, r, s, v, c, g, bin, dt, sdt, dt2, dt2_3, da, tm, dto, x, geo) VALUES
         (9007199254740993, 255, 1, -12.3400, 1.5, 0.1, 1.25, N'中文 ''q''', 'abc', 'xy', 'C2A6A2E8-7B4C-4D2A-9C5A-1C2D3E4F5A6B', 0x00FF10,
          '2024-02-29 13:05:09.997', '2024-02-29 13:05:00', '2024-02-29 13:05:09.1234567', '2024-02-29 13:05:09.123', '2024-02-29',
          '13:05:09.1234567', '2024-02-29 13:05:09.1234567 +08:00', '<a b=\"1\"/>', geography::Point(25, 121, 4326))",
    )
    .await;

    let dbs = meta::databases(&mut s).await.unwrap();
    assert!(dbs.iter().any(|d| d.name == "soapdb_test" && d.available));
    let meta::Objects { schemas, objects } = meta::objects(&mut s, "soapdb_test").await.unwrap();
    assert_eq!(schemas[0], "dbo");
    assert!(objects.iter().any(|o| o.name == "types" && o.kind == ObjectKind::Table));
    assert!(objects.iter().any(|o| o.name == "v_types" && o.kind == ObjectKind::View));
    let t = TableRef { database: "soapdb_test".into(), schema: "dbo".into(), name: "types".into() };
    let cols = meta::columns(&mut s, &t).await.unwrap();
    let by = |n: &str| cols.iter().find(|c| c.name == n).unwrap();
    assert_eq!(by("id").primary_key, Some(1));
    assert!(by("id").identity && by("calc").computed && by("geo").clr && !by("rv").writable && by("s").writable);
    assert_eq!(by("s").data_type, "nvarchar(50)");
    assert_eq!(by("dto").data_type, "datetimeoffset(7)");
    assert_eq!(meta::indexes(&mut s, &t).await.unwrap()[0].columns, ["id"]);
    let view = TableRef { name: "v_types".into(), ..t.clone() };
    assert!(meta::definition(&mut s, &view).await.unwrap().unwrap().contains("CREATE VIEW"));
    assert!(meta::completion(&mut s, "soapdb_test").await.unwrap()["dbo"]["types"].contains(&"dto".to_string()));

    let req = PageRequest { table: t.clone(), filter: String::new(), order: String::new(), offset: 0, limit: 10 };
    let (sql, page) = edit::page(&mut s, &req, &cols, &CancellationToken::new()).await.unwrap();
    assert!(sql.contains("[geo].ToString()"));
    let row: BTreeMap<String, Option<String>> = cols.iter().map(|c| c.name.clone()).zip(page.rows[0].clone()).collect();
    let v = |n: &str| row[n].clone().unwrap();
    assert_eq!(v("i"), "9007199254740993");
    assert_eq!(v("d"), "-12.3400");
    assert_eq!(v("s"), "中文 'q'");
    assert_eq!(v("g"), "C2A6A2E8-7B4C-4D2A-9C5A-1C2D3E4F5A6B");
    assert_eq!(v("bin"), "0x00FF10");
    assert_eq!(v("dt"), "2024-02-29 13:05:09.997");
    assert_eq!(v("sdt"), "2024-02-29 13:05:00");
    assert_eq!(v("dt2"), "2024-02-29 13:05:09.1234567");
    assert_eq!(v("dt2_3"), "2024-02-29 13:05:09.123");
    assert_eq!(v("tm"), "13:05:09.1234567");
    assert_eq!(v("dto"), "2024-02-29 13:05:09.1234567 +08:00");
    assert!(v("geo").starts_with("POINT (121 25"), "{}", v("geo"));
    assert_eq!(edit::count(&mut s, &t, "b = 1").await.unwrap(), 1);

    // Writing every displayed value back must find the same row: the original
    // values are the key (no-PK path) and also the new values.
    let writable: Vec<&str> =
        ["i", "t", "b", "d", "m", "s", "v", "c", "g", "bin", "dt", "sdt", "dt2", "dt2_3", "da", "tm", "dto", "x"].to_vec();
    let values: BTreeMap<String, Option<String>> = writable.iter().map(|n| (n.to_string(), row[*n].clone())).collect();
    let n = edit::apply(&mut s, &t, &cols, &[Change::Update { original: row.clone(), values }]).await.unwrap();
    assert_eq!(n, 1);
    let (_, after) = edit::page(&mut s, &req, &cols, &CancellationToken::new()).await.unwrap();
    for (i, c) in cols.iter().enumerate() {
        if c.name != "rv" {
            assert_eq!(after.rows[0][i], page.rows[0][i], "{} changed on round trip", c.name);
        }
    }

    // Insert, then a no-key table: update via all columns, conflict on duplicates.
    edit::apply(&mut s, &t, &cols, &[Change::Insert { values: [("s".to_string(), Some("new".to_string()))].into() }]).await.unwrap();
    assert_eq!(edit::count(&mut s, &t, "").await.unwrap(), 2);
    let nk = TableRef { name: "nokey".into(), ..t.clone() };
    let nk_cols = meta::columns(&mut s, &nk).await.unwrap();
    exec(&mut s, "INSERT dbo.nokey VALUES (1, N'x'), (1, N'x'), (2, NULL)").await;
    let orig = |a: &str, b: Option<&str>| -> BTreeMap<String, Option<String>> {
        [("a".to_string(), Some(a.to_string())), ("b".to_string(), b.map(str::to_string))].into()
    };
    let ok = Change::Update { original: orig("2", None), values: [("b".to_string(), Some("y".to_string()))].into() };
    let dup = Change::Delete { original: orig("1", Some("x")) };
    let err = edit::apply(&mut s, &nk, &nk_cols, &[ok.clone(), dup]).await.unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "{err}");
    assert_eq!(edit::count(&mut s, &nk, "b = 'y'").await.unwrap(), 0);
    edit::apply(&mut s, &nk, &nk_cols, &[ok]).await.unwrap();
    assert_eq!(edit::count(&mut s, &nk, "b = 'y'").await.unwrap(), 1);

    // Console behaviour: several results, row counts, errors with line numbers, transactions.
    let out = exec(&mut s, "SELECT 1 AS a; SELECT 'x' AS b, NULL AS c WHERE 1 = 0").await;
    assert_eq!(out.results.len(), 2);
    assert_eq!(out.results[1].columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    assert_eq!(exec(&mut s, "UPDATE dbo.nokey SET a = a").await.affected, Some(3));
    let (_, err) = s.run("SELECT 1\nSELECT * FROM nope", 10, &CancellationToken::new()).await;
    match err {
        Some(Error::Server { code: 208, line: 2, .. }) => {}
        other => panic!("{other:?}"),
    }
    exec(&mut s, "BEGIN TRAN").await;
    assert_eq!(s.info().await.unwrap().transactions, 1);
    exec(&mut s, "ROLLBACK").await;
    assert_eq!(s.info().await.unwrap().transactions, 0);
    let big = exec(&mut s, "SELECT TOP 3000 a.object_id FROM sys.all_objects a CROSS JOIN sys.all_objects b").await;
    assert_eq!((big.results[0].rows.len(), big.results[0].total), (1000, 3000));
}

#[tokio::test]
async fn cancel_stops_a_running_query_and_keeps_the_session() {
    let Some(mut s) = session(None).await else { return };
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        c2.cancel();
    });
    let started = std::time::Instant::now();
    let (_, err) = s.run("WAITFOR DELAY '00:00:20'; SELECT 1", 10, &cancel).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    match err {
        Some(Error::Cancelled) => {
            assert_eq!(exec(&mut s, "SELECT 42").await.results[0].rows[0][0].as_deref(), Some("42"));
        }
        // It was out of step; the caller reconnects.
        Some(e @ Error::Connection(_)) => assert!(e.is_fatal()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn bad_password_is_reported_as_login_failed() {
    let Some((p, _)) = profile() else { return };
    let err = Session::connect(&p, "wrong", None).await.err().unwrap();
    assert_eq!(err.server_code(), Some(soapdb_core::session::LOGIN_FAILED), "{err:?}");
}

#[tokio::test]
async fn console_runs_what_the_caret_or_selection_points_at() {
    let Some(mut s) = session(None).await else { return };
    let cancel = CancellationToken::new();
    let names = |out: &console::RunOutput| -> Vec<String> { out.results.iter().map(|r| r.set.columns[0].name.clone()).collect() };
    // Statements end at `;` and at blank lines; a block keeps its blank lines.
    let text = "select 1 as a; select 2 as b\n\nif 1 = 1\nbegin\n  select 3 as c\n\n  select 4 as d\nend\n\n\n\nselect 5 as e";
    let at = |needle: &str| text.find(needle).unwrap();
    async fn run(s: &mut Session, text: &str, from: usize, to: usize, all: bool) -> soapdb_core::Result<console::RunOutput> {
        console::run(s, text, (from, to), all, 100, &CancellationToken::new()).await
    }
    assert_eq!(names(&run(&mut s, text, 3, 3, false).await.unwrap()), ["a"]);
    assert_eq!(names(&run(&mut s, text, at("2 as b") + 6, at("2 as b") + 6, false).await.unwrap()), ["b"]);
    assert_eq!(names(&run(&mut s, text, at("4 as d"), at("4 as d"), false).await.unwrap()), ["c", "d"]);
    // A caret in the middle of a wide gap runs nothing.
    let gap = at("end\n\n\n\n") + 5;
    assert!(run(&mut s, text, gap, gap, false).await.is_err());
    let all = run(&mut s, text, 0, 0, true).await.unwrap();
    assert_eq!(names(&all), ["a", "b", "c", "d", "e"]);
    // A selection runs exactly that text.
    let sel = run(&mut s, text, at("select 5"), text.len(), false).await.unwrap();
    assert_eq!(names(&sel), ["e"]);
    assert_eq!(sel.range, Some((at("select 5"), text.len())));

    // GO repeats a batch; the error's line is counted from the top of the script.
    let script = "-- 中文 comment\nselect 'x' as x\nGO 2\nselect 1\nselect * from nope";
    let out = console::run(&mut s, script, (0, 0), true, 100, &cancel).await.unwrap();
    assert_eq!(out.results.len(), 3);
    let err = out.messages.iter().find(|m| m.kind == console::Kind::Error).unwrap();
    assert_eq!(err.line, Some(4));
    assert!(out.failed && out.info.is_some());

    exec(&mut s, "CREATE TABLE #t (a int); INSERT #t VALUES (1), (2)").await;
    let out = console::run(&mut s, "update #t set a = a", (0, 0), true, 100, &cancel).await.unwrap();
    assert!(out.messages[0].text.starts_with("2 rows affected"), "{:?}", out.messages);
}

#[tokio::test]
async fn connects_with_a_pasted_connection_string() {
    let Some((p, pw)) = profile() else { return };
    let port = p.port.unwrap_or(1433);
    let ado = connstr::format(&p, Some(&pw));
    let jdbc =
        format!("jdbc:sqlserver://{}:{port};databaseName=master;user={};password={{{pw}}};trustServerCertificate=true", p.host, p.user);
    for text in [ado, jdbc] {
        let parsed = connstr::parse(&text, &p).expect(&text);
        let mut s = Session::connect(&parsed.profile, &parsed.password.unwrap(), None).await.expect("connect");
        assert_eq!(s.info().await.unwrap().database, "master");
        s.close().await;
    }
}

const COMPARE_SOURCE: &[&str] = &[
    "CREATE SCHEMA sales",
    "CREATE FUNCTION dbo.f_double(@x int) RETURNS int AS BEGIN RETURN @x * 2 END",
    "CREATE TABLE dbo.customers (
       id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_customers PRIMARY KEY,
       name nvarchar(100) NOT NULL,
       email varchar(200) NULL,
       status tinyint NOT NULL CONSTRAINT DF_customers_status DEFAULT (1),
       created datetime2(3) NOT NULL DEFAULT (sysutcdatetime()),
       Note nvarchar(20) NULL,
       doubled AS (dbo.f_double(id)),
       name_upper AS (upper(name)),
       CONSTRAINT UQ_customers_name UNIQUE (name),
       CONSTRAINT CK_customers_status CHECK (status < 10))",
    "CREATE INDEX IX_customers_email ON dbo.customers (email DESC) INCLUDE (status) WHERE email IS NOT NULL",
    "CREATE TABLE sales.orders (
       id bigint NOT NULL PRIMARY KEY,
       customer_id int NOT NULL,
       total decimal(18,2) NOT NULL,
       CONSTRAINT FK_orders_customers FOREIGN KEY (customer_id) REFERENCES dbo.customers (id) ON DELETE CASCADE)",
    "CREATE VIEW dbo.v_customers AS SELECT id, name FROM dbo.customers",
    "CREATE VIEW dbo.a_first AS SELECT id FROM dbo.v_customers WHERE id < 10",
    "CREATE PROCEDURE dbo.p_get @id int AS SELECT * FROM dbo.customers WHERE id = @id",
    "CREATE TRIGGER dbo.tr_customers ON dbo.customers AFTER INSERT AS SET NOCOUNT ON",
];

const COMPARE_TARGET: &[&str] = &[
    "CREATE TABLE dbo.customers (
       id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_customers PRIMARY KEY,
       name nvarchar(50) NULL,
       status tinyint NOT NULL CONSTRAINT DF_customers_status DEFAULT (0),
       created datetime2(3) NOT NULL DEFAULT (sysutcdatetime()),
       note nvarchar(20) NULL,
       legacy int NULL,
       name_upper AS (upper(name)),
       CONSTRAINT UQ_customers_name UNIQUE (name),
       CONSTRAINT CK_customers_status CHECK (status < 5))",
    "CREATE INDEX IX_customers_legacy ON dbo.customers (legacy)",
    // Not in the source, and its foreign key stops working once customers.name is widened.
    "CREATE TABLE dbo.audit (
       id int NOT NULL PRIMARY KEY,
       customer_name nvarchar(50) NULL CONSTRAINT FK_audit_customers FOREIGN KEY REFERENCES dbo.customers (name))",
    "CREATE VIEW dbo.v_customers AS SELECT id FROM dbo.customers",
    "CREATE PROCEDURE dbo.p_old AS SELECT 1",
    "CREATE FUNCTION dbo.p_get() RETURNS int AS BEGIN RETURN 1 END",
    "INSERT dbo.customers (name, status, legacy) VALUES (N'kept', 3, 7)",
];

/// Creates each database afresh from its statements, and leaves the session in master.
async fn databases(s: &mut Session, list: &[(&str, &[&str])]) {
    for (db, setup) in list {
        fresh_database(s, db).await;
        for sql in *setup {
            exec(s, sql).await;
        }
    }
    s.use_database("master").await.unwrap();
}

async fn compared(s: &mut Session, source: &str, target: &str) -> compare::Comparison {
    let source = compare::read(s, source).await.unwrap();
    let target = compare::read(s, target).await.unwrap();
    compare::Comparison::new(source, target)
}

#[tokio::test]
async fn compare_makes_the_target_match_the_source() {
    let Some(mut s) = session(None).await else { return };
    let (src, dst) = ("soapdb_cmp_src", "soapdb_cmp_dst");
    databases(&mut s, &[(src, COMPARE_SOURCE), (dst, COMPARE_TARGET)]).await;
    async fn both(s: &mut Session) -> compare::Comparison {
        compared(s, "soapdb_cmp_src", "soapdb_cmp_dst").await
    }
    let cancel = CancellationToken::new();

    let source = compare::read(&mut s, src).await.unwrap();
    let same = compare::Comparison::new(source.clone(), source);
    assert!(same.differences.is_empty(), "{:#?}", same.differences);
    assert_eq!(same.identical, 8);

    let c = both(&mut s).await;
    let found: Vec<(String, compare::Change)> = c.differences.iter().map(|d| (d.id.clone(), d.change)).collect();
    use compare::Change::{Add, Modify, Remove};
    let expected = [
        ("schema:sales", Add),
        ("table:[dbo].[audit]", Remove),
        ("table:[dbo].[customers]", Modify),
        ("table:[sales].[orders]", Add),
        ("module:[dbo].[a_first]", Add),
        ("module:[dbo].[v_customers]", Modify),
        ("module:[dbo].[f_double]", Add),
        ("module:[dbo].[p_get]", Modify),
        ("module:[dbo].[p_old]", Remove),
        ("module:[dbo].[tr_customers]", Add),
    ];
    assert_eq!(found, expected.map(|(id, change)| (id.to_string(), change)));
    assert!(c.script(&[]).batches.is_empty());

    // Keeping dbo.audit: its foreign key can't be put back, so the whole script is undone.
    let all: Vec<String> = c.differences.iter().map(|d| d.id.clone()).collect();
    let without_audit: Vec<String> = all.iter().filter(|id| !id.contains("audit")).cloned().collect();
    let script = c.script(&without_audit);
    let failure = compare::apply(&mut s, dst, &script.batches, &cancel).await.unwrap().expect("should fail");
    assert!(failure.rolled_back, "{failure:?}");
    assert!(script.batches[failure.batch.unwrap()].contains("FK_audit_customers"), "{failure:?}");
    assert_eq!(s.info().await.unwrap().transactions, 0);
    assert_eq!(both(&mut s).await.differences.len(), expected.len());

    let script = c.script(&all);
    println!("{}", script.batches.join("\nGO\n"));
    for w in &script.warnings {
        println!("{:?} {} {}", w.level, w.object, w.text);
    }
    assert!(script.warnings.iter().any(|w| w.level == compare::Level::Danger && w.text.contains("[legacy]")));
    let failure = compare::apply(&mut s, dst, &script.batches, &cancel).await.unwrap();
    assert!(failure.is_none(), "{failure:?}");
    let after = both(&mut s).await;
    assert!(after.differences.is_empty(), "{:#?}", after.differences);

    // The row survived the column changes.
    let out = exec(&mut s, "SELECT name, status, email, name_upper, doubled, Note FROM soapdb_cmp_dst.dbo.customers").await;
    let row: Vec<Option<&str>> = out.results[0].rows[0].iter().map(|c| c.as_deref()).collect();
    assert_eq!(row, [Some("kept"), Some("3"), None, Some("KEPT"), Some("2"), None]);
    assert_eq!(out.results[0].columns[5].name, "Note");

    assert!(compare::apply(&mut s, "soapdb_no_such_db", &script.batches, &cancel).await.is_err());
}

/// A login that can read the data but not the definitions sees defaults as NULL;
/// comparing that would report every default as missing.
#[tokio::test]
async fn compare_refuses_a_database_whose_definitions_it_cannot_read() {
    let Some(mut s) = session(None).await else { return };
    let db = "soapdb_cmp_hidden";
    fresh_database(&mut s, db).await;
    exec(&mut s, "CREATE TABLE dbo.t (id int NOT NULL, status tinyint NOT NULL DEFAULT ((1)))").await;
    exec(&mut s, "IF SUSER_ID('soapdb_reader') IS NULL CREATE LOGIN soapdb_reader WITH PASSWORD = 'Soapdb_Reader#2026'").await;
    exec(&mut s, "CREATE USER soapdb_reader FOR LOGIN soapdb_reader; ALTER ROLE db_datareader ADD MEMBER soapdb_reader").await;
    assert!(compare::read(&mut s, db).await.is_ok());

    let (mut p, _) = profile().unwrap();
    p.user = "soapdb_reader".into();
    let mut reader = Session::connect(&p, "Soapdb_Reader#2026", Some(db)).await.expect("connect");
    let err = compare::read(&mut reader, db).await.err().expect("refused").to_string();
    assert!(err.contains("VIEW DEFINITION"), "{err}");
}

#[tokio::test]
async fn compare_moves_permissions_on_objects() {
    let Some(mut s) = session(None).await else { return };
    let (src, dst) = ("soapdb_perm_src", "soapdb_perm_dst");
    let common = [
        "CREATE ROLE bi",
        "CREATE ROLE ops",
        "CREATE TABLE dbo.supplier (id int NOT NULL PRIMARY KEY, name nvarchar(50) NULL)",
        "CREATE TABLE dbo.same (id int NOT NULL)",
        "GRANT SELECT ON dbo.same TO bi",
        "CREATE PROCEDURE dbo.p_get AS SELECT 1",
    ];
    let source = [
        "CREATE ROLE ghost",
        "GRANT SELECT ON dbo.supplier TO bi",
        "GRANT UPDATE ON dbo.supplier (name) TO ops",
        "GRANT INSERT ON dbo.supplier TO ghost",
        "GRANT EXECUTE ON dbo.p_get TO bi WITH GRANT OPTION",
        "CREATE VIEW dbo.v AS SELECT id FROM dbo.supplier",
        "GRANT SELECT ON dbo.v TO ops",
    ];
    let target = [
        "GRANT SELECT, VIEW DEFINITION ON dbo.supplier TO bi",
        "DENY DELETE ON dbo.supplier TO ops",
        "GRANT EXECUTE ON dbo.p_get TO ops WITH GRANT OPTION",
    ];
    databases(&mut s, &[(src, &[&common[..], &source].concat()), (dst, &[&common[..], &target].concat())]).await;
    async fn both(s: &mut Session) -> compare::Comparison {
        compared(s, "soapdb_perm_src", "soapdb_perm_dst").await
    }
    let ids = |c: &compare::Comparison| c.differences.iter().map(|d| d.id.clone()).collect::<Vec<_>>();

    let c = both(&mut s).await;
    assert_eq!(ids(&c), ["table:[dbo].[supplier]", "module:[dbo].[v]", "module:[dbo].[p_get]"]);
    let supplier = &c.differences[0];
    assert!(supplier.target.contains("GRANT VIEW DEFINITION ON OBJECT::[dbo].[supplier] TO [bi];"), "{}", supplier.target);
    assert!(supplier.source.contains("GRANT UPDATE ON OBJECT::[dbo].[supplier] ([name]) TO [ops];"), "{}", supplier.source);

    let script = c.script(&ids(&c));
    println!("{}", script.batches.join("\nGO\n"));
    // Nothing but permissions differs on these two, so neither is altered.
    assert!(!script.batches.iter().any(|b| b.contains("ALTER")), "{:?}", script.batches);
    assert!(script.warnings.iter().any(|w| w.text.contains("[ghost]")), "{:?}", script.warnings);
    let cancel = CancellationToken::new();
    let failure = compare::apply(&mut s, dst, &script.batches, &cancel).await.unwrap();
    assert!(failure.is_none(), "{failure:?}");

    // What is left is the permission of a role the target doesn't have.
    let c = both(&mut s).await;
    assert_eq!(ids(&c), ["table:[dbo].[supplier]"]);
    exec(&mut s, "USE soapdb_perm_dst; CREATE ROLE ghost; USE master").await;
    let c = both(&mut s).await;
    let script = c.script(&ids(&c));
    assert_eq!(script.batches.len(), 2, "{:?}", script.batches);
    assert!(compare::apply(&mut s, dst, &script.batches, &cancel).await.unwrap().is_none());
    assert!(both(&mut s).await.differences.is_empty());
}
