// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Live MySQL and MariaDB tests against the private servers from `node tools/mysql-fixture.mjs start`.
//! Run with `cargo test --test mysql -- --ignored`. Each test runs on both engines.
mod common;
use common::*;
use querywell_lib::core::changes::{Assign, Edit, NewValue};
use querywell_lib::core::dialect::Dialect;
use querywell_lib::core::export::Format;
use querywell_lib::drivers::{Target, TlsMode};
use querywell_lib::error::ErrorKind;
use querywell_lib::service::App;
use querywell_lib::service::live::NewSecrets;
use querywell_lib::service::run::Browse;
use querywell_lib::service::transfer::{ExportOptions, ImportPlan, Mapping, Source};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Engine {
    Mysql,
    Maria,
}
use Engine::*;

/// Both, or the one named in `QUERYWELL_TEST_ENGINE`.
fn engines() -> Vec<Engine> {
    match std::env::var("QUERYWELL_TEST_ENGINE").as_deref() {
        Ok("mysql") => vec![Mysql],
        Ok("mariadb") => vec![Maria],
        _ => vec![Mysql, Maria],
    }
}

fn target(e: Engine) -> Target {
    Target {
        host: "127.0.0.1".into(),
        port: if e == Mysql { 54342 } else { 54343 },
        user: "tester".into(),
        ..Default::default()
    }
}
fn secret(e: Engine) -> NewSecrets {
    let dir = if e == Mysql { "mysql" } else { "mariadb" };
    let text = std::fs::read_to_string(format!("../.fixtures/{dir}/password.txt"))
        .expect("run node tools/mysql-fixture.mjs start");
    NewSecrets {
        password: Some(text.trim().into()),
        ..Default::default()
    }
}
fn app() -> (tempfile::TempDir, Arc<App>) {
    querywell_lib::install_crypto();
    let dir = tempfile::tempdir().unwrap();
    let app = Arc::new(App::open(dir.path().into(), "Querywell (tests)").unwrap());
    (dir, app)
}
/// Every test works in a database of its own, so they can run side by side.
async fn ctx(e: Engine, db: &str) -> Ctx {
    let (dir, app) = app();
    let conn = connect(&app, profile("m", Dialect::Mysql, target(e)), secret(e)).await;
    let c = Ctx { app, dir, conn };
    let sql = format!("DROP DATABASE IF EXISTS {db}; CREATE DATABASE {db}; USE {db};");
    run(&c, "t", &sql).await.1.unwrap();
    c
}
fn clean(c: &Ctx) {
    c.app.delete_connection(&c.conn).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn values_are_exact() {
    for e in engines() {
        let c = ctx(e, "exact").await;
        run(&c, "t", "CREATE TABLE v (a bigint unsigned, b bigint, c decimal(65,30), d double, e tinyint(1), f varchar(10), g varchar(10),
            h varbinary(8), i json, j date, k datetime(6), l time, m bit(10), n enum('x','y'), o year, p text, q float);
            INSERT INTO v VALUES (18446744073709551615, -9223372036854775808, 12345678901234567890123456789012345.012345678901234567890123456789,
              0.1, 1, '', NULL, x'00ff27', '{\"n\": 9007199254740993}', '2024-02-29', '2024-02-29 23:59:59.999999', '-838:59:59', b'1000000001', 'y', 2024, 'Zoë 🚀 \\\\ ''', 0.1);").await.1.unwrap();
        let row = table(&c, "SELECT * FROM v").await.remove(0);
        println!("{e:?} {row:?}");
        assert_eq!(
            row,
            [
                "18446744073709551615",
                "-9223372036854775808",
                "12345678901234567890123456789012345.012345678901234567890123456789",
                "0.1",
                "1",
                "",
                "∅",
                "Binary:0x00ff27",
                "{\"n\": 9007199254740993}",
                "2024-02-29",
                "2024-02-29 23:59:59.999999",
                "-838:59:59",
                "513",
                "y",
                "2024",
                "Zoë 🚀 \\ '",
                "0.1"
            ],
            "{e:?}"
        );
        clean(&c);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn streams_and_cancels() {
    for e in engines() {
        let c = ctx(e, "stream").await;
        if e == Mysql {
            run(&c, "t", "SET SESSION cte_max_recursion_depth = 2000000")
                .await
                .1
                .unwrap();
        }
        let many = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000) SELECT a.i + 1000 * b.i AS i FROM n a, n b";
        let (ev, r) = run(&c, "t", many).await;
        r.unwrap();
        println!("{e:?} {:?}", ev.ends());
        assert_eq!(ev.ends(), [(1_000_000, "Complete".to_string())]);

        let slow = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000) SELECT a.i FROM n a, n b, n c";
        let app = c.app.clone();
        let stop = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let t = Instant::now();
            app.cancel("t").await;
            t
        });
        let (ev, _) = run(&c, "t", slow).await;
        let took = stop.await.unwrap().elapsed();
        println!("{e:?} cancel {took:?} {:?}", ev.ends());
        assert!(took < Duration::from_millis(1500), "{e:?} took {took:?}");
        assert_eq!(ev.ends()[0].1, "Cancelled");
        // A statement that sends nothing can be stopped too, and the tab still works.
        let app = c.app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            app.cancel("t").await;
        });
        let t = Instant::now();
        let _ = run(&c, "t", "SELECT SLEEP(20)").await;
        assert!(t.elapsed() < Duration::from_secs(3), "{e:?}");
        assert_eq!(table(&c, "SELECT 1").await, [["1"]]);

        // One quick cancel can be luck, so look at many.
        let mut times = Vec::new();
        // Delays from almost nothing up, to hit the moment before the statement begins.
        for i in 0..25 {
            let app = c.app.clone();
            let stop = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(i)).await;
                let t = Instant::now();
                app.cancel("t").await;
                t
            });
            let (_, r) = run(&c, "t", "SELECT SLEEP(20)").await;
            times.push(stop.await.unwrap().elapsed());
            assert_eq!(kind(r), ErrorKind::Cancelled);
        }
        times.sort();
        println!(
            "{e:?} 25 cancels: median {:?}, slowest {:?}",
            times[12], times[24]
        );
        assert!(times[12] < Duration::from_millis(300), "{e:?} {times:?}");

        let (ev, r) = run(&c, "t", "SELECT 1; SELECT 2; SELECT nope").await;
        let x = r.unwrap_err();
        println!("{x:?}");
        assert_eq!((ev.ends().len(), x.kind), (2, ErrorKind::Query));
        clean(&c);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn schema_edits_import_and_export() {
    for e in engines() {
        let c = ctx(e, "shop_a").await;
        run(&c, "t", "CREATE TABLE parent (id bigint unsigned AUTO_INCREMENT PRIMARY KEY, name varchar(20) NOT NULL UNIQUE);
            CREATE TABLE `child table` (id int PRIMARY KEY, parent_id bigint unsigned, amount decimal(20,4) DEFAULT 1.5, note text, raw blob, j json,
              twice decimal(21,4) AS (amount * 2) STORED, KEY by_parent (parent_id),
              CONSTRAINT child_fk FOREIGN KEY (parent_id) REFERENCES parent (id) ON DELETE CASCADE);
            CREATE VIEW v AS SELECT 1 AS one;
            INSERT INTO parent (name) VALUES ('a'), ('b');
            INSERT INTO `child table` (id, parent_id, amount, note, raw, j)
              WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900) SELECT i, 1 + i % 2, i, 'it''s \\\\ ok', x'0127ff', '{\"a\": 1}' FROM n;").await.1.unwrap();
        let live = c.app.live(&c.conn).unwrap();
        let cat = live.catalog(true).await.unwrap();
        let shop = cat.schemas.iter().find(|s| s.name == "shop_a").unwrap();
        assert_eq!(
            shop.tables
                .iter()
                .map(|t| (t.name.as_str(), t.kind.as_str()))
                .collect::<Vec<_>>(),
            [("child table", "table"), ("parent", "table"), ("v", "view")]
        );
        assert!(shop.tables[0].columns[6].generated);
        let keys: Vec<_> = cat
            .foreign_keys
            .iter()
            .filter(|f| f.schema == "shop_a")
            .collect();
        assert_eq!((keys.len(), keys[0].ref_table.as_str()), (1, "parent"));
        let d = live.detail("shop_a", "child table").await.unwrap();
        println!("{}\n{:?}", d.ddl, d.constraints);
        assert_eq!(d.indexes.len(), 2);
        assert!(d.ddl.contains("CREATE TABLE") && d.ddl.contains("ON DELETE CASCADE"));
        assert!(
            live.detail("shop_a", "v")
                .await
                .unwrap()
                .ddl
                .contains("VIEW")
        );

        let b = Browse {
            schema: "shop_a".into(),
            table: "child table".into(),
            filters: vec![],
            sort: None,
        };
        let ev = Events::default();
        let r = c.app.browse(&c.conn, "a", b, 100, ev.emit()).await.unwrap();
        assert_eq!((r.key, r.locked), (vec!["id".to_string()], None));
        let id = ev.results()[0].clone();
        let text = |column, t: &str| Assign {
            column,
            value: NewValue::Text { text: t.into() },
        };
        let edits = vec![
            Edit::Update {
                row: 0,
                values: vec![
                    text(2, "1234567890123456.7891"),
                    text(3, "back\\slash ' \" \n🚀"),
                    text(4, "0xdead"),
                    text(5, "{\"b\": 2}"),
                ],
            },
            Edit::Insert {
                values: vec![
                    text(0, "9001"),
                    Assign {
                        column: 2,
                        value: NewValue::Default,
                    },
                ],
            },
            Edit::Delete { row: 1 },
        ];
        let (plan, sql) = c.app.preview_changes(&id, edits).unwrap();
        println!("{sql:#?}");
        let was = table(&c, "SELECT * FROM shop_a.`child table` ORDER BY id").await;
        let done = c.app.apply_changes(&id, &plan).await.unwrap();
        assert_eq!(done.saved, 3);
        // Back to exactly how it was, and forward again.
        let now = table(&c, "SELECT * FROM shop_a.`child table` ORDER BY id").await;
        undo(&c, done.change.unwrap()).await;
        assert_eq!(
            table(&c, "SELECT * FROM shop_a.`child table` ORDER BY id").await,
            was
        );
        undo(&c, c.app.db.changes(None).unwrap()[0].id).await;
        assert_eq!(
            table(&c, "SELECT * FROM shop_a.`child table` ORDER BY id").await,
            now
        );
        assert_eq!(
            table(&c, "SELECT amount, note, raw, twice FROM shop_a.`child table` WHERE id IN (1, 2, 9001) ORDER BY id").await,
            [
                ["1234567890123456.7891", "back\\slash ' \" \n🚀", "Binary:0xdead", "2469135780246913.5782"],
                ["1.5000", "∅", "∅", "3.0000"]
            ]
        );
        // One bad change undoes the good one before it.
        let bad = vec![
            Edit::Update {
                row: 2,
                values: vec![text(3, "changed")],
            },
            Edit::Update {
                row: 3,
                values: vec![text(1, "777")],
            },
        ];
        let (plan, _) = c.app.preview_changes(&id, bad).unwrap();
        println!("{:?}", c.app.apply_changes(&id, &plan).await.unwrap_err());
        assert_eq!(
            table(
                &c,
                "SELECT count(*) FROM shop_a.`child table` WHERE note = 'changed'"
            )
            .await,
            [["0"]]
        );

        let f = c.dir.path().join("d.sql");
        c.app.files.add(&f);
        let path = f.display().to_string();
        let job = c.app.start_job("j");
        let o = ExportOptions {
            format: Format::Sql,
            header: true,
            ddl: true,
        };
        let tables = [
            ("shop_a".to_string(), "child table".to_string()),
            ("shop_a".into(), "parent".into()),
        ];
        c.app
            .export_tables(&c.conn, &tables, &path, &o, &job, &(Arc::new(|_| {}) as _))
            .await
            .unwrap();
        let dump = std::fs::read_to_string(&f).unwrap();
        println!("{}", dump.chars().take(1500).collect::<String>());
        std::fs::write(
            &f,
            format!(
                "DROP DATABASE IF EXISTS shop_b; CREATE DATABASE shop_b;\n{}",
                dump.replace("shop_a", "shop_b")
            ),
        )
        .unwrap();
        c.app
            .import_sql(&c.conn, &path, true, &job, &(Arc::new(|_| {}) as _))
            .await
            .unwrap();
        let sum = |s: &str| {
            format!(
                "SELECT count(*), sum(amount), sum(crc32(concat_ws('|', id, parent_id, amount, note, hex(raw), j))) FROM {s}.`child table`"
            )
        };
        assert_eq!(
            table(&c, &sum("shop_b")).await,
            table(&c, &sum("shop_a")).await
        );

        let f = c.dir.path().join("in.csv");
        std::fs::write(&f, "id,amount\n20001,2.5\n20002,x\n").unwrap();
        c.app.files.add(&f);
        let path = f.display().to_string();
        let (_, csv) = c
            .app
            .import_preview(&path, Source::Csv, None, Dialect::Mysql)
            .unwrap();
        let map = |source, n: &str| Mapping {
            source,
            column: n.into(),
            type_name: String::new(),
        };
        let plan = ImportPlan {
            source: Source::Csv,
            csv,
            schema: "shop_a".into(),
            table: "child table".into(),
            create: false,
            mapping: vec![map(0, "id"), map(1, "amount")],
        };
        let x = c
            .app
            .import(&c.conn, &path, &plan, &job, &(Arc::new(|_| {}) as _))
            .await
            .unwrap_err();
        assert!(x.message.starts_with("Row 2, amount:"), "{x:?}");
        assert_eq!(
            table(
                &c,
                "SELECT count(*) FROM shop_a.`child table` WHERE id > 20000"
            )
            .await,
            [["0"]]
        );
        run(&c, "t", "DROP DATABASE shop_b").await.1.unwrap();
        clean(&c);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn passwords_tls_and_read_only() {
    for e in engines() {
        let c = ctx(e, "guard").await;
        run(&c, "t", "CREATE TABLE ro (a int)").await.1.unwrap();
        for tls in [TlsMode::Disable, TlsMode::Require] {
            let t = Target { tls, ..target(e) };
            let id = connect(&c.app, profile("tls", Dialect::Mysql, t), secret(e)).await;
            let k = Ctx {
                app: c.app.clone(),
                dir: tempfile::tempdir().unwrap(),
                conn: id,
            };
            let cipher = table(&k, "SHOW STATUS LIKE 'Ssl_cipher'").await[0][1].clone();
            println!("{e:?} {tls:?} {cipher}");
            assert_eq!(cipher.is_empty(), tls == TlsMode::Disable);
            clean(&k);
        }
        // Its own certificate is not trusted, so the strict mode must refuse.
        let t = Target {
            tls: TlsMode::Verify,
            ..target(e)
        };
        let p = c
            .app
            .save_connection(profile("v", Dialect::Mysql, t), secret(e))
            .unwrap();
        assert_eq!(kind(c.app.connect(&p.id).await), ErrorKind::Tls, "{e:?}");
        c.app.delete_connection(&p.id).unwrap();

        let wrong = NewSecrets {
            password: Some("wrong".into()),
            ..Default::default()
        };
        let p = c
            .app
            .save_connection(profile("w", Dialect::Mysql, target(e)), wrong)
            .unwrap();
        assert_eq!(kind(c.app.connect(&p.id).await), ErrorKind::Auth);
        c.app.delete_connection(&p.id).unwrap();

        let mut p = profile("ro", Dialect::Mysql, target(e));
        p.read_only = true;
        let id = connect(&c.app, p, secret(e)).await;
        let k = Ctx {
            app: c.app.clone(),
            dir: tempfile::tempdir().unwrap(),
            conn: id,
        };
        assert_eq!(
            kind(run(&k, "t", "INSERT INTO guard.ro VALUES (1)").await.1),
            ErrorKind::ReadOnly
        );
        assert_eq!(table(&k, "SELECT count(*) FROM guard.ro").await, [["0"]]);
        clean(&k);
        clean(&c);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn a_large_schema_loads_quickly() {
    for e in engines() {
        let c = ctx(e, "large").await;
        let tables: String = (0..200)
            .map(|i| format!("CREATE TABLE t{i} (a int, b int, c1 text, c2 text, c3 text, c4 text, PRIMARY KEY (b, a));"))
            .collect();
        run(&c, "t", &tables).await.1.unwrap();
        let live = c.app.live(&c.conn).unwrap();
        let t = Instant::now();
        let cat = live.catalog(true).await.unwrap();
        println!("{e:?} catalog in {:?}", t.elapsed());
        assert!(
            t.elapsed() < Duration::from_secs(6),
            "{e:?}: {:?}",
            t.elapsed()
        );
        let large = cat.schemas.iter().find(|s| s.name == "large").unwrap();
        assert_eq!(large.tables.len(), 200);
        let ranks: Vec<_> = large.tables[7].columns.iter().map(|c| c.pk).collect();
        assert_eq!(ranks, [2, 1, 0, 0, 0, 0]);
        run(&c, "t", "DROP DATABASE large").await.1.unwrap();
        clean(&c);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the MySQL fixtures"]
async fn a_change_is_shown_first_and_can_be_undone_exactly() {
    for e in engines() {
        let c = ctx(e, "undoing").await;
        run(&c, "t", "CREATE TABLE a (id bigint unsigned AUTO_INCREMENT PRIMARY KEY, n varchar(30), amount decimal(30,10), at timestamp(6) NULL,
              d datetime(3), raw blob, j json, f double, b bit(9), y year, touched timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP);
            INSERT INTO a (n, amount, at, d, raw, j, f, b, y, touched) VALUES ('it''s \\\\', 12345678901234567890.0123456789, '2024-02-29 23:59:59.999999',
              '2024-01-01 00:00:00.123', x'00ff', '{\"n\": 1}', 0.1, b'100000001', 2024, '2001-02-03 04:05:06'), ('two', 2, NULL, NULL, NULL, NULL, NULL, NULL, NULL, '2001-02-03 04:05:06');
            CREATE TABLE old (id int PRIMARY KEY, n int) ENGINE = MyISAM; INSERT INTO old VALUES (1, 1);
            CREATE TABLE child (id int PRIMARY KEY, a_id bigint unsigned, FOREIGN KEY (a_id) REFERENCES a (id) ON DELETE CASCADE); INSERT INTO child VALUES (1, 2)").await.1.unwrap();
        c.app.live(&c.conn).unwrap().catalog(true).await.unwrap();
        let all = "SELECT * FROM undoing.a ORDER BY id";
        let was = table(&c, all).await;
        // The session's own database and time zone count.
        run(&c, "g", "USE undoing; SET time_zone = '+05:30'")
            .await
            .1
            .unwrap();
        let (p, id) = guarded(
            &c,
            "UPDATE a SET n = 'x', at = '2020-01-01', amount = 1, b = 1 # all",
        )
        .await;
        assert_eq!((p.total, p.changed, p.lasting), (2, 2, None));
        assert!(p.sheets[0].columns.iter().any(|c| c == "touched"));
        undo(&c, id.unwrap()).await;
        assert_eq!(table(&c, all).await, was, "{e:?}");
        let (_, id) = guarded(&c, "DELETE FROM `a` WHERE n LIKE 'it%'").await;
        undo(&c, id.unwrap()).await;
        assert_eq!(table(&c, all).await, was, "{e:?}");
        let (p, id) = guarded(&c, "DELETE FROM a WHERE id = 2").await;
        assert_eq!((p.linked[0].deleted, p.lasting), (1, None));
        undo(&c, id.unwrap()).await;
        assert_eq!(
            table(&c, "SELECT id, a_id FROM undoing.child").await,
            [["1", "2"]]
        );
        assert_eq!(table(&c, all).await, was, "{e:?}");
        // MyISAM cannot roll back, so it must never be tried.
        let my = "UPDATE old SET n = 2";
        let p = c.app.preview_run(&c.conn, "g", my).await.unwrap().unwrap();
        assert!(p.blind.unwrap().contains("InnoDB"));
        assert_eq!(table(&c, "SELECT n FROM undoing.old").await, [["1"]]);
        // A transaction that is open without BEGIN is left alone.
        run(&c, "g", "SET autocommit = 0; UPDATE child SET a_id = NULL")
            .await
            .1
            .unwrap();
        assert!(
            c.app
                .preview_run(&c.conn, "g", "DELETE FROM a")
                .await
                .unwrap()
                .unwrap()
                .blind
                .is_some()
        );
        run(&c, "g", "ROLLBACK").await.1.unwrap();

        // A row added in the grid is found by the key the server gave it.
        c.app.close_tab("g").await;
        let b = Browse {
            schema: "undoing".into(),
            table: "a".into(),
            filters: vec![],
            sort: None,
        };
        let ev = Events::default();
        c.app.browse(&c.conn, "b", b, 100, ev.emit()).await.unwrap();
        let add = Edit::Insert {
            values: vec![Assign {
                column: 1,
                value: NewValue::Text { text: "new".into() },
            }],
        };
        let id = ev.results()[0].clone();
        let was = table(&c, all).await;
        let (plan, _) = c.app.preview_changes(&id, vec![add]).unwrap();
        let done = c.app.apply_changes(&id, &plan).await.unwrap();
        assert_eq!(table(&c, all).await.len(), was.len() + 1);
        undo(&c, done.change.unwrap()).await;
        assert_eq!(table(&c, all).await, was);
        clean(&c);
    }
}
