// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! The risky parts proven against real SQLite files: streaming, cancel, exact values,
//! edits, import and export.
mod common;
use common::*;
use querywell_lib::core::changes::{Assign, Edit, NewValue};
use querywell_lib::core::export::Format;
use querywell_lib::core::import::CsvOptions;
use querywell_lib::core::value::Kind;
use querywell_lib::core::view::{Filter, Op, Sort};
use querywell_lib::error::ErrorKind;
use querywell_lib::service::run::{Browse, BrowseFilter, RunOptions};
use querywell_lib::service::transfer::{ExportOptions, ImportPlan, Mapping, Progress, Source};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MILLION: &str =
    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000)
    SELECT i, 'row ' || i AS label, i * 1.5 AS amount, CASE WHEN i % 7 THEN i END AS maybe FROM n";

fn quiet() -> Progress {
    Arc::new(|_| {})
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_a_million_rows_then_sorts_and_filters_them() {
    let c = sqlite("").await;
    let e = Events::default();
    let started = Instant::now();
    let task = {
        let (app, conn, emit) = (c.app.clone(), c.conn.clone(), e.emit());
        tokio::spawn(async move {
            app.run(&conn, "a", MILLION, RunOptions::default(), emit)
                .await
        })
    };
    // Rows can be read long before the query ends.
    while e.results().is_empty() || c.app.rows(&e.results()[0], 0, 50).unwrap().len() < 50 {
        assert!(started.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let first = started.elapsed();
    task.await.unwrap().unwrap();
    let all = started.elapsed();
    let id = e.results()[0].clone();
    assert_eq!(e.ends(), [(1_000_000, "Complete".into())]);
    assert_eq!(
        show(&c, &id, 999_999, 5),
        [["1000000", "row 1000000", "1500000.0", "1000000"]]
    );

    let t = Instant::now();
    let n = c
        .app
        .set_view(
            &id,
            &[],
            Some(Sort {
                column: 0,
                descending: true,
            }),
        )
        .unwrap();
    assert_eq!(
        (n, show(&c, &id, 0, 1)[0][0].as_str()),
        (1_000_000, "1000000")
    );
    let sorted = t.elapsed();
    let n = c
        .app
        .set_view(
            &id,
            &[Filter {
                column: 3,
                op: Op::IsNull,
                value: String::new(),
            }],
            Some(Sort {
                column: 2,
                descending: false,
            }),
        )
        .unwrap();
    assert_eq!((n, show(&c, &id, 0, 1)[0][0].as_str()), (142_857, "7"));
    assert_eq!(c.app.set_view(&id, &[], None).unwrap(), 1_000_000);
    println!("first rows {first:?}, all rows {all:?}, sort {sorted:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_stops_an_endless_query_and_keeps_the_tab_usable() {
    let c = sqlite("").await;
    for sql in [
        // One that streams for ever, and one that never returns a row.
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n",
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n",
    ] {
        let e = Events::default();
        let task = {
            let (app, conn, emit) = (c.app.clone(), c.conn.clone(), e.emit());
            tokio::spawn(async move { app.run(&conn, "a", sql, RunOptions::default(), emit).await })
        };
        tokio::time::sleep(Duration::from_millis(250)).await;
        let t = Instant::now();
        c.app.cancel("a").await;
        assert_eq!(kind(task.await.unwrap()), ErrorKind::Cancelled);
        assert!(
            // Shared build machines are slow; an endless query never gets here.
            t.elapsed() < Duration::from_secs(3),
            "{:?}",
            t.elapsed()
        );
        // The rows that had arrived are kept; a query with none has no result to end.
        assert!(
            e.ends().iter().all(|e| e.1 == "Cancelled")
                && e.ends().len() == usize::from(!sql.contains("count"))
        );
        let (e, r) = run(&c, "a", "SELECT 42").await;
        r.unwrap();
        assert_eq!(show(&c, &e.results()[0], 0, 1), [["42"]]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn values_are_exact() {
    let c = sqlite(
        "CREATE TABLE v (a INTEGER, d DECIMAL(30,10), r REAL, t TEXT, b BLOB, j JSON, n TEXT);
         INSERT INTO v VALUES (9223372036854775807, '12345678901234567890.0123456789', 0.1, '', x'00ff10', '{\"n\": 9007199254740993}', NULL);
         INSERT INTO v VALUES (-9223372036854775808, 7, 1e300, 'naïve 😀', x'', 'null', 'NULL');",
    )
    .await;
    assert_eq!(
        table(&c, "SELECT * FROM v").await,
        [
            // SQLite itself stores the oversized decimal as a REAL, so that is what is shown.
            [
                "9223372036854775807",
                "Real:1.2345678901234567e19",
                "0.1",
                "",
                "Binary:0x00ff10",
                "{\"n\": 9007199254740993}",
                "∅"
            ],
            [
                "-9223372036854775808",
                "Int:7",
                "1e300",
                "naïve 😀",
                "Binary:0x",
                "null",
                "NULL"
            ],
        ]
        .map(|r| r.map(String::from).to_vec())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn several_results_errors_and_limits() {
    let c = sqlite("CREATE TABLE t (a INTEGER)").await;
    let (e, r) = run(
        &c,
        "a",
        "SELECT 1; INSERT INTO t VALUES (1), (2); SELECT a FROM t;",
    )
    .await;
    assert_eq!(r.unwrap().statements, 3);
    assert_eq!(e.results().len(), 2);

    let e = Events::default();
    let o = RunOptions {
        offset: 100,
        row_limit: 1,
        ..Default::default()
    };
    let err = c
        .app
        .run(
            &c.conn,
            "a",
            "SELECT a FROM t; SELECT 'é', nope FROM t",
            o,
            e.emit(),
        )
        .await
        .unwrap_err();
    assert_eq!(e.ends(), [(1, "Limited".into())]);
    assert_eq!(err.position, Some(100 + 29), "{err:?}");
    assert!(err.message.contains("nope"));

    // Unconfirmed statements that would touch every row do not run.
    let r = c
        .app
        .run(
            &c.conn,
            "a",
            "DELETE FROM t",
            RunOptions::default(),
            e.emit(),
        )
        .await;
    assert_eq!(kind(r), ErrorKind::Input);
    assert_eq!(table(&c, "SELECT count(*) FROM t").await, [["2"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn read_only_holds_even_when_the_sql_check_is_skipped() {
    let c = sqlite("CREATE TABLE t (a INTEGER)").await;
    let mut p = c.app.db.profile(&c.conn).unwrap();
    p.read_only = true;
    c.app.save_connection(p, Default::default()).unwrap();
    c.app.connect(&c.conn).await.unwrap();
    assert_eq!(
        kind(run(&c, "a", "INSERT INTO t VALUES (1)").await.1),
        ErrorKind::ReadOnly
    );
    let mut d = c.app.live(&c.conn).unwrap().open_driver().await.unwrap();
    assert!(
        querywell_lib::drivers::execute(d.as_mut(), "INSERT INTO t VALUES (1)")
            .await
            .is_err()
    );
    assert_eq!(table(&c, "SELECT count(*) FROM t").await, [["0"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn tabs_have_their_own_transactions() {
    let c = sqlite("PRAGMA journal_mode = WAL; CREATE TABLE t (a INTEGER)").await;
    assert_eq!(
        run(&c, "a", "BEGIN; INSERT INTO t VALUES (1)")
            .await
            .1
            .unwrap()
            .in_transaction,
        Some(true)
    );
    let (e, _) = run(&c, "b", "SELECT count(*) FROM t").await;
    assert_eq!(show(&c, &e.results()[0], 0, 1), [["0"]]);
    assert_eq!(
        run(&c, "a", "COMMIT").await.1.unwrap().in_transaction,
        Some(false)
    );
    let (e, _) = run(&c, "b", "SELECT count(*) FROM t").await;
    assert_eq!(show(&c, &e.results()[0], 0, 1), [["1"]]);
}

fn browse(filters: Vec<BrowseFilter>, sort: Option<(String, bool)>) -> Browse {
    Browse {
        schema: "main".into(),
        table: "items".into(),
        filters,
        sort,
    }
}
fn text(column: usize, text: &str) -> Assign {
    Assign {
        column,
        value: NewValue::Text { text: text.into() },
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn staged_edits_are_exact_and_all_or_nothing() {
    let c = sqlite(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, big INTEGER, note TEXT DEFAULT 'x');
         INSERT INTO items VALUES (1, 'one', 9007199254740993, NULL), (2, 'two', 2, ''), (3, 'three', 3, 'c');",
    )
    .await;
    let e = Events::default();
    let b = c
        .app
        .browse(
            &c.conn,
            "a",
            browse(vec![], Some(("id".into(), true))),
            100,
            e.emit(),
        )
        .await
        .unwrap();
    assert_eq!((b.key, b.locked), (vec!["id".to_string()], None));
    let id = e.results()[0].clone();
    let edits = vec![
        Edit::Update {
            row: 2,
            values: vec![
                text(2, "9007199254740995"),
                Assign {
                    column: 3,
                    value: NewValue::Null,
                },
            ],
        },
        Edit::Delete { row: 0 },
        Edit::Insert {
            values: vec![text(1, "O'Brien")],
        },
    ];
    let (plan, sql) = c.app.preview_changes(&id, edits).unwrap();
    println!("{sql:#?}");
    assert_eq!(sql.len(), 3);
    assert!(
        sql.iter().any(|s| s.contains("9007199254740995"))
            && sql.iter().any(|s| s.contains("'O''Brien'"))
    );
    let was = table(&c, "SELECT * FROM items").await;
    let done = c.app.apply_changes(&id, &plan).await.unwrap();
    assert_eq!(done.saved, 3);
    // Back to exactly how it was, and forward again.
    let now = table(&c, "SELECT * FROM items").await;
    undo(&c, done.change.unwrap()).await;
    assert_eq!(table(&c, "SELECT * FROM items").await, was);
    undo(&c, c.app.db.changes(None).unwrap()[0].id).await;
    assert_eq!(table(&c, "SELECT * FROM items").await, now);
    assert_eq!(
        kind(c.app.apply_changes(&id, &plan).await),
        ErrorKind::Stale
    );
    assert_eq!(
        table(&c, "SELECT * FROM items").await,
        [
            ["1", "one", "9007199254740995", "∅"],
            ["2", "two", "2", ""],
            ["3", "O'Brien", "∅", "x"]
        ]
    );

    // A row that changed since it was read stops the whole set.
    let e = Events::default();
    c.app
        .browse(&c.conn, "a", browse(vec![], None), 100, e.emit())
        .await
        .unwrap();
    let id = e.results()[0].clone();
    let edits = vec![
        Edit::Update {
            row: 0,
            values: vec![text(1, "mine")],
        },
        Edit::Update {
            row: 1,
            values: vec![text(1, "mine")],
        },
    ];
    let (plan, _) = c.app.preview_changes(&id, edits).unwrap();
    c.app.close_tab("t").await;
    run(&c, "b", "UPDATE items SET name = 'theirs' WHERE id = 2")
        .await
        .1
        .unwrap();
    assert_eq!(
        kind(c.app.apply_changes(&id, &plan).await),
        ErrorKind::Stale
    );
    c.app.close_tab("b").await;
    assert_eq!(
        table(&c, "SELECT name FROM items ORDER BY id LIMIT 2").await,
        [["one"], ["theirs"]]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn browse_filters_on_the_server() {
    let c = sqlite("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items VALUES (1, '50% off'), (2, '500 off'), (10, NULL);").await;
    let f = |column: &str, kind, op, value: &str| BrowseFilter {
        column: column.into(),
        kind,
        op,
        value: value.into(),
    };
    for (filter, expect) in [
        (f("name", Kind::Text, Op::Contains, "0%"), vec!["1"]),
        (f("name", Kind::Text, Op::IsNull, ""), vec!["10"]),
        (f("id", Kind::Int, Op::Gte, "2"), vec!["2", "10"]),
    ] {
        let e = Events::default();
        c.app
            .browse(&c.conn, "a", browse(vec![filter], None), 100, e.emit())
            .await
            .unwrap();
        let ids: Vec<String> = show(&c, &e.results()[0], 0, 10)
            .into_iter()
            .map(|r| r[0].clone())
            .collect();
        assert_eq!(ids, expect);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_and_imports_round_trip() {
    let c = sqlite("").await;
    c.app.create_sample().unwrap();
    let sample = c
        .app
        .db
        .profiles()
        .unwrap()
        .into_iter()
        .find(|p| p.sample)
        .unwrap()
        .id;
    c.app.connect(&sample).await.unwrap();
    let cat = c.app.live(&sample).unwrap().catalog(false).await.unwrap();
    let all: Vec<(String, String)> = cat.schemas[0]
        .tables
        .iter()
        .filter(|t| t.kind == "table")
        .map(|t| ("main".into(), t.name.clone()))
        .collect();
    assert_eq!(all.len(), 7);

    // Everything as SQL, loaded into an empty database.
    let file = c.dir.path().join("dump.sql");
    c.app.files.add(&file);
    let job = c.app.start_job("j");
    let path = file.display().to_string();
    let o = ExportOptions {
        format: Format::Sql,
        header: true,
        ddl: true,
    };
    let done = c
        .app
        .export_tables(&sample, &all, &path, &o, &job, &quiet())
        .await
        .unwrap();
    println!("dump: {done:?}");
    let t = Instant::now();
    c.app
        .import_sql(&c.conn, &path, true, &job, &quiet())
        .await
        .unwrap();
    println!("load: {:?}", t.elapsed());
    let sum = "SELECT count(*), sum(quantity * unit_price), (SELECT count(*) FROM customers WHERE notes = ''), (SELECT count(*) FROM customers WHERE notes IS NULL), (SELECT group_concat(hex(barcode)) FROM products), (SELECT count(*) FROM sqlite_master WHERE type = 'index') FROM order_items";
    let copy = table(&c, sum).await;
    let original = Ctx {
        app: c.app.clone(),
        dir: tempfile::tempdir().unwrap(),
        conn: sample,
    };
    assert_eq!(copy, table(&original, sum).await);

    // CSV keeps NULL and empty text apart and big numbers whole.
    run(&c, "t", "CREATE TABLE src (id INTEGER, t TEXT); INSERT INTO src VALUES (9007199254740993, NULL), (2, ''), (3, 'a,\"b\"\nc');").await.1.unwrap();
    for (format, source, name) in [
        (Format::Csv, Source::Csv, "x.csv"),
        (Format::Json, Source::Json, "x.json"),
    ] {
        let file = c.dir.path().join(name);
        let path = file.display().to_string();
        let o = ExportOptions {
            format,
            header: true,
            ddl: false,
        };
        assert_eq!(
            kind(
                c.app
                    .export_tables(
                        &c.conn,
                        &[("main".into(), "src".into())],
                        &path,
                        &o,
                        &job,
                        &quiet()
                    )
                    .await
            ),
            ErrorKind::Input
        );
        c.app.files.add(&file);
        c.app
            .export_tables(
                &c.conn,
                &[("main".into(), "src".into())],
                &path,
                &o,
                &job,
                &quiet(),
            )
            .await
            .unwrap();
        let (p, csv) = c
            .app
            .import_preview(
                &path,
                source,
                None,
                querywell_lib::core::dialect::Dialect::Sqlite,
            )
            .unwrap();
        assert_eq!(
            (p.names.clone(), p.kinds[0]),
            (vec!["id".to_string(), "t".into()], Kind::Int)
        );
        let plan = ImportPlan {
            source,
            csv,
            schema: "main".into(),
            table: format!("copy_{}", name.replace('.', "_")),
            create: true,
            mapping: p
                .names
                .iter()
                .zip(&p.types)
                .enumerate()
                .map(|(i, (n, t))| Mapping {
                    source: i,
                    column: n.clone(),
                    type_name: t.clone(),
                })
                .collect(),
        };
        assert_eq!(
            c.app
                .import(&c.conn, &path, &plan, &job, &quiet())
                .await
                .unwrap()
                .rows,
            3
        );
        assert_eq!(
            table(&c, &format!("SELECT * FROM {}", plan.table)).await,
            [["9007199254740993", "∅"], ["2", ""], ["3", "a,\"b\"\nc"]]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_row_or_cancel_leaves_the_table_untouched() {
    let c = sqlite("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)").await;
    let file = c.dir.path().join("in.csv");
    let mut s = String::from("id,name\n");
    (0..200_000).for_each(|i| s.push_str(&format!("{i},n{i}\n")));
    s.push_str("5,duplicate\n");
    std::fs::write(&file, s).unwrap();
    c.app.files.add(&file);
    let path = file.display().to_string();
    let map = |i, n: &str| Mapping {
        source: i,
        column: n.into(),
        type_name: String::new(),
    };
    let plan = ImportPlan {
        source: Source::Csv,
        csv: CsvOptions {
            delimiter: ',',
            header: true,
            empty_is_null: true,
        },
        schema: "main".into(),
        table: "items".into(),
        create: false,
        mapping: vec![map(0, "id"), map(1, "name")],
    };
    let job = c.app.start_job("j");
    let e = c
        .app
        .import(&c.conn, &path, &plan, &job, &quiet())
        .await
        .unwrap_err();
    assert!(e.message.contains("Rows 200001"), "{e:?}");
    assert_eq!(table(&c, "SELECT count(*) FROM items").await, [["0"]]);

    let app = c.app.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = std::sync::Mutex::new(Some(tx));
    let first: Progress = Arc::new(move |_| {
        if let Some(t) = tx.lock().unwrap().take() {
            let _ = t.send(());
        }
    });
    tokio::spawn(async move {
        rx.await.unwrap();
        app.cancel_job("j").await;
    });
    assert_eq!(
        kind(c.app.import(&c.conn, &path, &plan, &job, &first).await),
        ErrorKind::Cancelled
    );
    assert_eq!(table(&c, "SELECT count(*) FROM items").await, [["0"]]);
}

const SHOP: &str = "CREATE TABLE a (id INTEGER PRIMARY KEY, n TEXT, price DECIMAL(30,10), raw BLOB, up TEXT GENERATED ALWAYS AS (upper(n)));
    CREATE TABLE b (id INTEGER PRIMARY KEY, a_id INTEGER REFERENCES a (id) ON DELETE CASCADE);
    CREATE TABLE nokey (x);
    INSERT INTO a (n, price, raw) VALUES ('it''s', '12345678901234567890.0123456789', x'00ff'), ('two', 2, NULL), (NULL, 3, x'');
    INSERT INTO b VALUES (1, 1), (2, 1);";

#[tokio::test(flavor = "multi_thread")]
async fn a_change_is_shown_first_and_can_be_undone_exactly() {
    let c = sqlite(SHOP).await;
    let all = "SELECT * FROM a ORDER BY id";
    let was = table(&c, all).await;
    let up = "UPDATE a SET n = 'x', price = price + 1 WHERE id < 3 -- two rows";
    let p = c.app.preview_run(&c.conn, "g", up).await.unwrap().unwrap();
    assert_eq!(
        (p.total, p.changed, p.same, p.sheets[0].rows.len()),
        (2, 2, 0, 2)
    );
    assert_eq!(p.lasting, None);
    let s = &p.sheets[0];
    assert_eq!((s.key[0].as_str(), s.columns[0].as_str()), ("id", "n"));
    assert_eq!(
        s.rows[0].cells[0],
        Some((Some("it's".into()), Some("x".into())))
    );
    assert_eq!(table(&c, all).await, was, "a preview keeps nothing");

    // Someone changes a row while the preview is on screen.
    run(&c, "t", "UPDATE a SET n = 'late' WHERE id = 2")
        .await
        .1
        .unwrap();
    let e = approve(&c, up, &p.id).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Stale);
    assert_eq!(table(&c, all).await[0], was[0], "nothing ran");
    run(&c, "t", "UPDATE a SET n = 'two' WHERE id = 2")
        .await
        .1
        .unwrap();
    assert_eq!(table(&c, all).await, was);

    let (_, id) = guarded(&c, up).await;
    assert_ne!(table(&c, all).await, was);
    assert_eq!(undo(&c, id.unwrap()).await.rows, 2);
    assert_eq!(table(&c, all).await, was);
    assert_eq!(
        kind(c.app.undo_preview(id.unwrap()).await),
        ErrorKind::Input,
        "once is enough"
    );
    // An undo can be undone.
    let last = c.app.db.changes(None).unwrap()[0].clone();
    assert_eq!(last.verb, "UNDO");
    undo(&c, last.id).await;
    assert_eq!(table(&c, all).await[0][1], "x");
    undo(&c, c.app.db.changes(None).unwrap()[0].id).await;
    assert_eq!(table(&c, all).await, was);

    // Deleted rows come back whole, but only where nothing else went with them.
    let (p, id) = guarded(&c, "DELETE FROM a WHERE id >= 2").await;
    assert!(p.delete && p.linked.is_empty());
    assert_eq!(table(&c, all).await.len(), 1);
    undo(&c, id.unwrap()).await;
    assert_eq!(table(&c, all).await, was);
    let (p, id) = guarded(&c, "DELETE FROM a").await;
    assert_eq!((p.linked[0].table.as_str(), p.linked[0].deleted), ("b", 2));
    assert_eq!(table(&c, "SELECT count(*) FROM b").await, [["0"]]);
    // The rows that went with them come back in the same transaction.
    assert_eq!(undo(&c, id.unwrap()).await.rows, 5);
    assert_eq!(table(&c, all).await, was);
    assert_eq!(
        table(&c, "SELECT count(*), sum(a_id) FROM b").await,
        [["2", "2"]]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_undo_leaves_newer_changes_alone() {
    let c = sqlite(SHOP).await;
    let (_, id) = guarded(&c, "UPDATE a SET n = 'x'").await;
    // A script of several statements keeps each change as well.
    run(
        &c,
        "t",
        "UPDATE a SET n = 'newer' WHERE id = 1; UPDATE a SET price = 9 WHERE id = 2",
    )
    .await
    .1
    .unwrap();
    let p = c.app.undo_preview(id.unwrap()).await.unwrap();
    assert_eq!((p.changed, p.skipped), (2, 1));
    c.app.undo_apply(&p.id).await.unwrap();
    let now = table(&c, "SELECT n, price FROM a ORDER BY id").await;
    assert_eq!(now[0][0], "newer");
    assert_eq!(
        now[1],
        ["two", "Int:9"],
        "other columns keep their new values"
    );
    let kept = c.app.db.changes(None).unwrap();
    assert_eq!(
        kept.iter().map(|k| k.verb.as_str()).collect::<Vec<_>>(),
        ["UNDO", "UPDATE", "UPDATE", "UPDATE"]
    );
    // The rows on disk cannot be read without this person's account.
    let data = c.app.db.change_data(kept[2].id).unwrap().unwrap();
    assert!(!data.windows(5).any(|w| w == b"newer"));
    c.app.set_undo_days(0).unwrap();
    assert!(c.app.db.changes(None).unwrap().is_empty());
    let (_, id) = guarded(&c, "UPDATE a SET n = 'y'").await;
    assert_eq!(id, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_guarded_still_runs() {
    let c = sqlite(SHOP).await;
    let shown = |sql: &'static str| c.app.preview_run(&c.conn, "g", sql);
    let blind = async |sql: &'static str| shown(sql).await.unwrap().unwrap().blind.unwrap();
    assert!(
        blind("UPDATE nokey SET x = 1")
            .await
            .contains("primary key")
    );
    assert!(
        blind("UPDATE a SET n = 1 WHERE id IN (SELECT id FROM a LIMIT 1)")
            .await
            .contains("LIMIT")
    );
    assert!(
        blind("UPDATE a SET n = 1 WHERE random() > 0")
            .await
            .contains("written in a way")
    );
    assert!(shown("SELECT 1").await.unwrap().is_none());
    assert!(
        shown("DELETE FROM a; DELETE FROM b")
            .await
            .unwrap()
            .is_none()
    );
    // Other tables may take part, and a row they meet twice still counts once.
    let was = table(&c, "SELECT * FROM a ORDER BY id").await;
    for sql in [
        "UPDATE a SET n = 'b' || b.id FROM b WHERE b.a_id = a.id",
        "WITH hit AS (SELECT a_id FROM b) UPDATE a SET n = 'w' WHERE id IN (SELECT a_id FROM hit)",
        "WITH hit AS (SELECT a_id FROM b ORDER BY id LIMIT 1) DELETE FROM a WHERE id IN (SELECT a_id FROM hit)",
    ] {
        let (p, id) = guarded(&c, sql).await;
        assert_eq!((p.total, p.lasting), (1, None), "{sql}");
        assert_ne!(table(&c, "SELECT * FROM a ORDER BY id").await, was);
        undo(&c, id.unwrap()).await;
        assert_eq!(table(&c, "SELECT * FROM a ORDER BY id").await, was, "{sql}");
    }
    // A mistake fails in the preview as it would in the run.
    assert_eq!(kind(shown("UPDATE a SET nope = 1").await), ErrorKind::Query);
    assert_eq!(kind(shown("UPDATE a SET id = 1").await), ErrorKind::Query);
    // New keys: shown and run, with no way back.
    let (p, id) = guarded(&c, "UPDATE a SET id = id + 10 WHERE id > 1").await;
    assert!(p.lasting.is_some() && id.is_none());
    // Inside the user's own transaction nothing is wrapped or kept.
    run(&c, "g", "BEGIN").await.1.unwrap();
    assert!(shown("DELETE FROM b").await.unwrap().is_none());
    run(&c, "g", "DELETE FROM b; ROLLBACK").await.1.unwrap();
    assert_eq!(table(&c, "SELECT count(*) FROM b").await, [["2"]]);
    // Past the limit it says so, with the true count.
    run(&c, "t", "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 12000) INSERT INTO b SELECT i + 100, NULL FROM n")
        .await
        .1
        .unwrap();
    let (p, id) = guarded(&c, "DELETE FROM b WHERE id > 100").await;
    assert_eq!((p.total, p.lasting.is_some(), id), (12_000, true, None));
    assert_eq!(table(&c, "SELECT count(*) FROM b").await, [["2"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_spreads_is_put_back_whole() {
    let c = sqlite(
        "CREATE TABLE team (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE person (id INTEGER PRIMARY KEY, team_id INTEGER REFERENCES team ON DELETE CASCADE,
           boss INTEGER REFERENCES person ON DELETE CASCADE);
         CREATE TABLE note (a INTEGER, b INTEGER, person_id INTEGER REFERENCES person ON DELETE CASCADE, body TEXT, PRIMARY KEY (a, b));
         CREATE TABLE task (id INTEGER PRIMARY KEY, owner INTEGER REFERENCES person ON DELETE SET NULL, title TEXT);
         CREATE TABLE loose (person_id INTEGER REFERENCES person ON DELETE CASCADE);
         INSERT INTO team VALUES (1, 'red'), (2, 'blue');
         INSERT INTO person VALUES (1, 1, NULL), (2, 2, 1), (3, 2, 2), (4, 2, NULL);
         INSERT INTO note VALUES (1, 1, 3, 'x'), (1, 2, 4, 'y');
         INSERT INTO task VALUES (1, 3, 'a'), (2, 4, 'b');",
    )
    .await;
    let dump = async || {
        let mut all = Vec::new();
        for t in ["team", "person", "note", "task"] {
            all.push(table(&c, &format!("SELECT * FROM {t} ORDER BY 1, 2")).await);
        }
        all
    };
    let was = dump().await;
    let (p, id) = guarded(&c, "DELETE FROM team WHERE name = 'red'").await;
    let mut linked: Vec<_> = p
        .linked
        .iter()
        .map(|l| (l.table.as_str(), l.deleted, l.cleared))
        .collect();
    linked.sort();
    assert_eq!(linked, [("note", 1, 0), ("person", 3, 0), ("task", 0, 1)]);
    assert_eq!((p.total, p.lasting), (1, None));
    let gone = dump().await;
    assert_eq!(gone[1].len(), 1);
    undo(&c, id.unwrap()).await;
    assert_eq!(dump().await, was);
    // And away again.
    undo(&c, c.app.db.changes(None).unwrap()[0].id).await;
    assert_eq!(dump().await, gone);
    undo(&c, c.app.db.changes(None).unwrap()[0].id).await;

    // A row that points at itself or its own table goes and comes back once.
    let (p, id) = guarded(&c, "DELETE FROM person WHERE id <= 2").await;
    assert_eq!((p.total, p.lasting), (2, None));
    undo(&c, id.unwrap()).await;
    assert_eq!(dump().await, was);

    // Without a key there is no way to find the row again, so it says so.
    run(&c, "t", "INSERT INTO loose VALUES (4)")
        .await
        .1
        .unwrap();
    let (p, id) = guarded(&c, "DELETE FROM person WHERE id = 4").await;
    assert!(p.lasting.unwrap().contains("loose") && id.is_none());
}
