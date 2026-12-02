//! Runs against a real SQL Server when SOAPDB_TEST_HOST is set, e.g.
//! SOAPDB_TEST_HOST=localhost SOAPDB_TEST_PORT=14330 SOAPDB_TEST_PASSWORD=… cargo test --test live

use std::collections::BTreeMap;
use std::time::Duration;

use soapdb_core::edit::{self, Change, PageRequest};
use soapdb_core::meta::{self, ObjectKind, TableRef};
use soapdb_core::{CancellationToken, Encryption, Error, Profile, Session};
use soapdb_core::{connstr, console};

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
    exec(&mut s, "IF DB_ID('soapdb_test') IS NOT NULL BEGIN ALTER DATABASE soapdb_test SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE soapdb_test END").await;
    exec(&mut s, "CREATE DATABASE soapdb_test").await;
    s.use_database("soapdb_test").await.unwrap();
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

/// What a console does with the caret, selections, `GO n` and errors.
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
    // A caret in the middle of a wide gap runs nothing (was: the statement above).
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

    // A plain UPDATE reports how many rows it touched.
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
