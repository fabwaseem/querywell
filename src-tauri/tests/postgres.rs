// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Live PostgreSQL tests against the private cluster from `node tools/pg-fixture.mjs start`.
//! Run with `cargo test --test postgres -- --ignored`.
mod common;
use common::*;
use querywell_lib::core::changes::{Assign, Edit, NewValue};
use querywell_lib::core::dialect::Dialect;
use querywell_lib::core::export::Format;
use querywell_lib::drivers::{SshAuth, SshConfig, Target, TlsMode};
use querywell_lib::error::ErrorKind;
use querywell_lib::service::App;
use querywell_lib::service::live::{Connected, NewSecrets};
use querywell_lib::service::run::{Browse, RunOptions};
use querywell_lib::service::transfer::{ExportOptions, ImportPlan, Mapping, Source};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PORT: u16 = 54341;

fn password() -> String {
    std::fs::read_to_string("../.fixtures/pg-password.txt")
        .expect("run node tools/pg-fixture.mjs start")
        .trim()
        .into()
}
fn target() -> Target {
    Target {
        host: "localhost".into(),
        port: PORT,
        user: "tester".into(),
        database: "postgres".into(),
        ..Default::default()
    }
}
fn secret() -> NewSecrets {
    NewSecrets {
        password: Some(password()),
        ..Default::default()
    }
}

async fn ctx(schema: &str) -> Ctx {
    querywell_lib::install_crypto();
    let dir = tempfile::tempdir().unwrap();
    let app = Arc::new(App::open(dir.path().into(), "Querywell (tests)").unwrap());
    let conn = connect(&app, profile("pg", Dialect::Postgres, target()), secret()).await;
    let c = Ctx { app, dir, conn };
    if !schema.is_empty() {
        run(&c, "t", schema).await.1.unwrap();
    }
    c
}
fn clean(c: &Ctx) {
    c.app.delete_connection(&c.conn).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn values_are_exact() {
    let c = ctx("").await;
    let sql = "SELECT 9223372036854775807::int8, 12345678901234567890.01234567890123456789::numeric, 'NaN'::numeric, 0.1::float8,
        true, ''::text, NULL::text, '\\x00ff'::bytea, '{\"n\": 9007199254740993}'::json, '2024-02-29'::date,
        '2024-02-29 23:59:59.999999+00'::timestamptz AT TIME ZONE 'UTC', '1 mon 2 days'::interval, ARRAY[1,NULL,3],
        'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::uuid, 'infinity'::timestamp, '1.50'::numeric(5,2)";
    assert_eq!(
        table(&c, sql).await[0],
        [
            "9223372036854775807",
            "12345678901234567890.01234567890123456789",
            "NaN",
            "0.1",
            "true",
            "",
            "∅",
            "Binary:0x00ff",
            "{\"n\": 9007199254740993}",
            "2024-02-29",
            "2024-02-29 23:59:59.999999",
            "1 mon 2 days",
            "{1,NULL,3}",
            "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11",
            "infinity",
            "1.50"
        ]
    );
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn streams_cancels_and_reports_positions() {
    let c = ctx("").await;
    let t = Instant::now();
    let (e, r) = run(
        &c,
        "a",
        "SELECT i, md5(i::text), i * 1.5 FROM generate_series(1, 1000000) i",
    )
    .await;
    r.unwrap();
    println!("a million rows: {:?}", t.elapsed());
    assert_eq!(show(&c, &e.results()[0], 999_999, 1)[0][2], "1500000.0");

    for sql in [
        "SELECT pg_sleep(30)",
        "SELECT generate_series(1, 1000000000)",
    ] {
        let e = Events::default();
        let task = {
            let (app, conn, emit) = (c.app.clone(), c.conn.clone(), e.emit());
            tokio::spawn(async move { app.run(&conn, "a", sql, RunOptions::default(), emit).await })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        let t = Instant::now();
        c.app.cancel("a").await;
        assert_eq!(kind(task.await.unwrap()), ErrorKind::Cancelled);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        run(&c, "a", "SELECT 1").await.1.unwrap();
    }
    // A limited read must also leave the session clean.
    let e = Events::default();
    c.app
        .run(
            &c.conn,
            "a",
            "SELECT generate_series(1, 1000000000)",
            RunOptions {
                row_limit: 10,
                ..Default::default()
            },
            e.emit(),
        )
        .await
        .unwrap();
    assert_eq!(e.ends(), [(10, "Limited".into())]);
    let err = run(&c, "a", "SELECT 1;\nSELECT 'é', nope")
        .await
        .1
        .unwrap_err();
    assert_eq!(err.position, Some(22), "{err:?}");
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn schema_edits_import_export_and_plans() {
    let c = ctx("DROP SCHEMA IF EXISTS shop CASCADE; CREATE SCHEMA shop;
        CREATE TYPE shop.mood AS ENUM ('ok', 'bad');
        CREATE TABLE shop.parent (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name varchar(20) NOT NULL UNIQUE);
        CREATE TABLE shop.\"Child Table\" (id int PRIMARY KEY, parent_id bigint REFERENCES shop.parent (id) ON DELETE CASCADE,
            n serial, amount numeric(20,4) DEFAULT 1.5 CHECK (amount > 0), m shop.mood, tags text[], j jsonb, at timestamptz, raw bytea);
        CREATE INDEX child_parent ON shop.\"Child Table\" (parent_id) WHERE amount > 5;
        CREATE VIEW shop.v AS SELECT 1 AS one;
        INSERT INTO shop.parent (name) VALUES ('a'), ('b');
        INSERT INTO shop.\"Child Table\" SELECT i, 1 + i % 2, i, i, 'ok', '{x,y}', '{\"a\": 1}', '2024-01-01Z', '\\x01' FROM generate_series(1, 3000) i;").await;
    let live = c.app.live(&c.conn).unwrap();
    let cat = live.catalog(true).await.unwrap();
    let shop = cat.schemas.iter().find(|s| s.name == "shop").unwrap();
    assert_eq!(
        shop.tables
            .iter()
            .map(|t| (t.name.as_str(), t.kind.as_str()))
            .collect::<Vec<_>>(),
        [("Child Table", "table"), ("parent", "table"), ("v", "view")]
    );
    assert!(shop.tables[1].columns[0].generated && shop.tables[1].columns[0].pk == 1);
    assert_eq!(
        cat.foreign_keys
            .iter()
            .filter(|f| f.schema == "shop")
            .count(),
        1
    );
    let d = live.detail("shop", "Child Table").await.unwrap();
    println!("{}", d.ddl);
    assert_eq!(d.indexes.len(), 2);
    assert!(
        live.detail("shop", "parent")
            .await
            .unwrap()
            .ddl
            .contains("GENERATED ALWAYS AS IDENTITY")
    );
    assert!(
        d.ddl.contains("numeric(20,4)")
            && d.ddl.contains("WHERE")
            && d.ddl.contains("ON DELETE CASCADE")
    );

    let b = Browse {
        schema: "shop".into(),
        table: "Child Table".into(),
        filters: vec![],
        sort: None,
    };
    let e = Events::default();
    let r = c.app.browse(&c.conn, "a", b, 100, e.emit()).await.unwrap();
    assert_eq!(
        (r.key, r.locked, e.ends()),
        (
            vec!["id".to_string()],
            None,
            vec![(100, "Limited".to_string())]
        )
    );
    let id = e.results()[0].clone();
    let text = |column, t: &str| Assign {
        column,
        value: NewValue::Text { text: t.into() },
    };
    let edits = vec![
        Edit::Update {
            row: 0,
            values: vec![
                text(3, "1234567890123456.7891"),
                text(4, "bad"),
                text(5, "{p,q}"),
                text(6, "{\"b\": 2}"),
                text(8, "0xdead"),
            ],
        },
        Edit::Insert {
            values: vec![
                text(0, "9001"),
                Assign {
                    column: 3,
                    value: NewValue::Default,
                },
            ],
        },
        Edit::Delete { row: 1 },
    ];
    let (plan, sql) = c.app.preview_changes(&id, edits).unwrap();
    println!("{sql:#?}");
    let was = table(&c, "SELECT * FROM shop.\"Child Table\" ORDER BY id").await;
    let done = c.app.apply_changes(&id, &plan).await.unwrap();
    assert_eq!(done.saved, 3);
    // Back to exactly how it was, and forward again.
    let now = table(&c, "SELECT * FROM shop.\"Child Table\" ORDER BY id").await;
    undo(&c, done.change.unwrap()).await;
    assert_eq!(
        table(&c, "SELECT * FROM shop.\"Child Table\" ORDER BY id").await,
        was
    );
    undo(&c, c.app.db.changes(None).unwrap()[0].id).await;
    assert_eq!(
        table(&c, "SELECT * FROM shop.\"Child Table\" ORDER BY id").await,
        now
    );
    assert_eq!(
        table(&c, "SELECT amount, m, tags, j, raw FROM shop.\"Child Table\" WHERE id IN (1, 2, 9001) ORDER BY id").await,
        [["1234567890123456.7891", "bad", "{p,q}", "{\"b\": 2}", "Binary:0xdead"], ["1.5000", "∅", "∅", "∅", "∅"]]
    );

    // Export with DDL, then load into another schema by renaming it.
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
        ("shop".to_string(), "Child Table".to_string()),
        ("shop".into(), "parent".into()),
    ];
    c.app
        .export_tables(&c.conn, &tables, &path, &o, &job, &(Arc::new(|_| {}) as _))
        .await
        .unwrap();
    let dump = std::fs::read_to_string(&f).unwrap();
    println!("{}", &dump[..1200]);
    std::fs::write(&f, format!("DROP SCHEMA IF EXISTS copy CASCADE; CREATE SCHEMA copy; CREATE TYPE copy.mood AS ENUM ('ok', 'bad');\n{}", dump.replace("\"shop\"", "\"copy\"").replace("shop.", "copy."))).unwrap();
    c.app
        .import_sql(&c.conn, &path, true, &job, &(Arc::new(|_| {}) as _))
        .await
        .unwrap();
    let sum = |s: &str| {
        format!(
            "SELECT count(*), sum(amount), md5(string_agg(t::text, '' ORDER BY id)) FROM {s}.\"Child Table\" t"
        )
    };
    assert_eq!(table(&c, &sum("copy")).await, table(&c, &sum("shop")).await);

    // The copy keeps numbering where the original stopped.
    run(&c, "t", "INSERT INTO copy.parent (name) VALUES ('c')")
        .await
        .1
        .unwrap();
    assert_eq!(table(&c, "SELECT max(id) FROM copy.parent").await, [["3"]]);

    let f = c.dir.path().join("in.csv");
    std::fs::write(&f, "id;amount;at\n20001;2,5;x\n").unwrap();
    c.app.files.add(&f);
    let path = f.display().to_string();
    let (p, csv) = c
        .app
        .import_preview(&path, Source::Csv, None, Dialect::Postgres)
        .unwrap();
    assert_eq!((p.delimiter, p.names.len()), (';', 3));
    let map = |source, n: &str| Mapping {
        source,
        column: n.into(),
        type_name: String::new(),
    };
    let plan = ImportPlan {
        source: Source::Csv,
        csv,
        schema: "shop".into(),
        table: "Child Table".into(),
        create: false,
        mapping: vec![map(0, "id"), map(1, "amount")],
    };
    let e = c
        .app
        .import(&c.conn, &path, &plan, &job, &(Arc::new(|_| {}) as _))
        .await
        .unwrap_err();
    println!("{e:?}");
    assert!(e.message.contains("amount"));

    let p = c
        .app
        .explain(
            &c.conn,
            "SELECT * FROM shop.\"Child Table\" c JOIN shop.parent p ON p.id = c.parent_id",
            true,
        )
        .await
        .unwrap();
    assert!(p.analyzed && !p.root.children.is_empty());
    c.app
        .explain(&c.conn, "DELETE FROM shop.parent", true)
        .await
        .unwrap();
    assert_eq!(table(&c, "SELECT count(*) FROM shop.parent").await, [["2"]]);
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn passwords_tls_and_read_only() {
    let c = ctx("CREATE TABLE IF NOT EXISTS ro (a int)").await;
    let wrong = NewSecrets {
        password: Some("wrong".into()),
        ..Default::default()
    };
    assert_eq!(
        kind(
            c.app
                .test(profile("x", Dialect::Postgres, target()), wrong)
                .await
        ),
        ErrorKind::Auth
    );
    let closed = Target {
        port: 54399,
        ..target()
    };
    assert_eq!(
        kind(
            c.app
                .test(profile("x", Dialect::Postgres, closed), secret())
                .await
        ),
        ErrorKind::Connect
    );

    let ssl = |tls, ca: &str| Target {
        tls,
        ca_path: ca.into(),
        ..target()
    };
    let uses = async |t: Target| {
        let app = App::open(
            tempfile::tempdir().unwrap().path().into(),
            "Querywell (tests)",
        )
        .unwrap();
        let p = app
            .save_connection(profile("x", Dialect::Postgres, t), secret())
            .unwrap();
        app.connect(&p.id).await.unwrap();
        let mut d = app.live(&p.id).unwrap().open_driver().await.unwrap();
        let r = querywell_lib::drivers::query(
            d.as_mut(),
            "SELECT ssl::int FROM pg_stat_ssl WHERE pid = pg_backend_pid()",
        )
        .await
        .unwrap();
        app.delete_connection(&p.id).unwrap();
        r[0][0].clone().unwrap()
    };
    assert_eq!(uses(ssl(TlsMode::Disable, "")).await, "0");
    assert_eq!(uses(ssl(TlsMode::Require, "")).await, "1");
    assert_eq!(
        uses(ssl(TlsMode::Verify, "../.fixtures/pg/server.crt")).await,
        "1"
    );
    // Not signed by anyone this PC trusts.
    assert_eq!(
        kind(
            c.app
                .test(
                    profile("x", Dialect::Postgres, ssl(TlsMode::Verify, "")),
                    secret()
                )
                .await
        ),
        ErrorKind::Tls
    );

    let mut p = c.app.db.profile(&c.conn).unwrap();
    p.read_only = true;
    c.app.save_connection(p, NewSecrets::default()).unwrap();
    c.app.connect(&c.conn).await.unwrap();
    assert_eq!(
        kind(run(&c, "a", "INSERT INTO ro VALUES (1)").await.1),
        ErrorKind::ReadOnly
    );
    let mut d = c.app.live(&c.conn).unwrap().open_driver().await.unwrap();
    assert!(
        querywell_lib::drivers::execute(d.as_mut(), "INSERT INTO ro VALUES (1)")
            .await
            .is_err()
    );
    clean(&c);
}

/// A small SSH server that forwards connections, so the tunnel is tested for real.
mod ssh {
    use russh::keys::{Algorithm, HashAlg, PrivateKey, PublicKey};
    use russh::server::{Auth, Config, Handler, Msg, Session};
    use russh::{Channel, server};
    use std::sync::Arc;

    /// The one key the server accepts.
    pub static AUTHORISED: std::sync::OnceLock<PublicKey> = std::sync::OnceLock::new();
    pub struct Forward;
    impl Handler for Forward {
        type Error = russh::Error;
        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if (user, password) == ("hop", "open sesame") {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }
        async fn auth_publickey(
            &mut self,
            _: &str,
            key: server::VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            let known = AUTHORISED
                .get()
                .is_some_and(|k| k.key_data() == key.public_key.key_data());
            Ok(if known { Auth::Accept } else { Auth::reject() })
        }
        async fn channel_open_direct_tcpip(
            &mut self,
            channel: Channel<Msg>,
            host: &str,
            port: u32,
            _: &str,
            _: u32,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            let to = (host.to_string(), port as u16);
            reply.accept().await;
            tokio::spawn(async move {
                let mut tcp = tokio::net::TcpStream::connect(to).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut tcp).await;
            });
            Ok(())
        }
    }

    pub async fn start() -> (u16, String) {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let print = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let mut config = Config::default();
        config.keys = vec![key];
        let config = Arc::new(config);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let config = config.clone();
                tokio::spawn(async move {
                    if let Ok(r) = server::run_stream(config, s, Forward).await {
                        let _ = r.await;
                    }
                });
            }
        });
        (port, print)
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn connects_through_an_ssh_tunnel_only_after_the_key_is_trusted() {
    let c = ctx("").await;
    let (port, print) = ssh::start().await;
    let ssh = SshConfig {
        enabled: true,
        host: "127.0.0.1".into(),
        port,
        user: "hop".into(),
        auth: SshAuth::Password,
        key_path: String::new(),
    };
    let t = Target {
        ssh,
        tls: TlsMode::Verify,
        ca_path: "../.fixtures/pg/server.crt".into(),
        ..target()
    };
    let s = |p: &str| NewSecrets {
        ssh_password: Some(p.into()),
        ..secret()
    };
    let Connected::HostKey { key } = c
        .app
        .test(profile("x", Dialect::Postgres, t.clone()), s("open sesame"))
        .await
        .unwrap()
    else {
        panic!("an unknown host key was accepted")
    };
    assert_eq!(
        (key.fingerprint.as_str(), key.previous),
        (print.as_str(), None)
    );
    c.app
        .db
        .trust_host("127.0.0.1", port, &key.algorithm, &key.fingerprint)
        .unwrap();
    assert_eq!(
        kind(
            c.app
                .test(profile("x", Dialect::Postgres, t.clone()), s("wrong"))
                .await
        ),
        ErrorKind::Tunnel
    );
    let r = c
        .app
        .test(profile("x", Dialect::Postgres, t.clone()), s("open sesame"))
        .await
        .unwrap();
    println!("{r:?}");
    assert!(matches!(r, Connected::Ready { .. }));
    // A different key for a known host is reported, never accepted.
    c.app
        .db
        .trust_host("127.0.0.1", port, "ssh-ed25519", "SHA256:something-else")
        .unwrap();
    let r = c
        .app
        .test(profile("x", Dialect::Postgres, t), s("open sesame"))
        .await
        .unwrap();
    assert!(matches!(r, Connected::HostKey { key } if key.previous.is_some()));
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn signs_in_to_ssh_with_a_locked_key_file() {
    use russh::keys::ssh_key::LineEnding;
    use russh::keys::{Algorithm, PrivateKey};
    let c = ctx("").await;
    let (port, _) = ssh::start().await;
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    ssh::AUTHORISED.set(key.public_key().clone()).unwrap();
    let write = |name: &str, k: &PrivateKey| {
        let path = c.dir.path().join(name);
        std::fs::write(&path, k.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
        path.to_string_lossy().into_owned()
    };
    let locked = write(
        "locked",
        &key.encrypt(&mut rand::rng(), "let me in").unwrap(),
    );
    let other = write(
        "other",
        &PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap(),
    );
    let go = async |path: &str, pass: Option<&str>| {
        let t = Target {
            ssh: SshConfig {
                enabled: true,
                host: "127.0.0.1".into(),
                port,
                user: "hop".into(),
                auth: SshAuth::Key,
                key_path: path.into(),
            },
            ..target()
        };
        let s = NewSecrets {
            ssh_passphrase: pass.map(Into::into),
            ..secret()
        };
        c.app.test(profile("x", Dialect::Postgres, t), s).await
    };
    let Connected::HostKey { key: host } = go(&locked, Some("let me in")).await.unwrap() else {
        panic!("an unknown host key was accepted")
    };
    c.app
        .db
        .trust_host("127.0.0.1", port, &host.algorithm, &host.fingerprint)
        .unwrap();
    assert!(matches!(
        go(&locked, Some("let me in")).await.unwrap(),
        Connected::Ready { .. }
    ));
    for (path, pass) in [(&locked, Some("wrong")), (&locked, None), (&other, None)] {
        assert_eq!(kind(go(path, pass).await), ErrorKind::Tunnel);
    }
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn a_cancel_is_never_lost() {
    let c = ctx("").await;
    run(&c, "t", "SELECT 1").await.1.unwrap();
    let mut times = Vec::new();
    // Delays from almost nothing up, to hit the moment before a statement begins, and the
    // moment between two.
    for i in 0..25 {
        let app = c.app.clone();
        let stop = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1 + i)).await;
            let t = Instant::now();
            app.cancel("t").await;
            t
        });
        let (_, r) = run(
            &c,
            "t",
            "SELECT 1; SELECT pg_sleep(20); SELECT pg_sleep(20)",
        )
        .await;
        times.push(stop.await.unwrap().elapsed());
        assert_eq!(kind(r), ErrorKind::Cancelled);
    }
    times.sort();
    println!(
        "25 cancels: median {:?}, slowest {:?}",
        times[12], times[24]
    );
    assert!(times[24] < Duration::from_secs(2), "{times:?}");
    let (_, r) = run(&c, "t", "SELECT 1").await;
    r.unwrap();
    clean(&c);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the PostgreSQL fixture"]
async fn a_change_is_shown_first_and_can_be_undone_exactly() {
    let c = ctx("DROP SCHEMA IF EXISTS guard CASCADE; CREATE SCHEMA guard;
        CREATE TABLE guard.\"T 1\" (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, n text, amount numeric(30,10), at timestamptz DEFAULT now(),
          tags text[], j jsonb, raw bytea, span interval, f float8, f4 real, twice numeric GENERATED ALWAYS AS (amount * 2) STORED);
        CREATE TABLE guard.child (id int PRIMARY KEY, t_id bigint REFERENCES guard.\"T 1\" (id) ON DELETE SET NULL);
        INSERT INTO guard.\"T 1\" (n, amount, at, tags, j, raw, span, f, f4) SELECT 'it''s ' || i, i * 1.0000000001, '2024-02-29 23:59:59.999999+02',
          ARRAY['a,b', NULL, i::text], '{\"n\": 9007199254740993}', '\\x00ff', '1 mon 2 days 03:04:05.6', 0.1 + i, 1.1 * i FROM generate_series(1, 700) i;
        INSERT INTO guard.child VALUES (1, 700);
        CREATE TABLE guard.stamped (id int PRIMARY KEY, n int, changed timestamptz);
        INSERT INTO guard.stamped VALUES (1, 1, '2000-01-01');
        CREATE FUNCTION guard.stamp() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.changed := clock_timestamp(); RETURN NEW; END $$;
        CREATE TRIGGER s BEFORE UPDATE ON guard.stamped FOR EACH ROW EXECUTE FUNCTION guard.stamp();
        CREATE TABLE guard.late (id int PRIMARY KEY, up int REFERENCES guard.late (id) DEFERRABLE INITIALLY DEFERRED);
        INSERT INTO guard.late VALUES (1, NULL)").await;
    c.app.live(&c.conn).unwrap().catalog(true).await.unwrap();
    let all = "SELECT * FROM guard.\"T 1\" ORDER BY id";
    let was = table(&c, all).await;
    // The name is found the way this session would find it.
    run(&c, "g", "SET search_path = guard").await.1.unwrap();
    let up = "UPDATE \"T 1\" AS x SET n = upper(n), amount = amount / 3, tags = NULL, j = j || '{\"b\": 1}', at = now(), f4 = f4 / 3 WHERE x.id <= 650 /* most */";
    let (p, id) = guarded(&c, up).await;
    assert_eq!(
        (p.total, p.changed, p.sheets[0].rows.len()),
        (650, 650, 200)
    );
    assert_eq!((p.lasting, p.triggers), (None, false));
    assert_ne!(table(&c, all).await, was);
    let r = undo(&c, id.unwrap()).await;
    assert_eq!((r.rows, r.differs.len()), (650, 0));
    assert_eq!(table(&c, all).await, was);

    let (_, id) = guarded(&c, "DELETE FROM \"T 1\" WHERE id < 650").await;
    assert_eq!(table(&c, all).await.len(), 51);
    undo(&c, id.unwrap()).await;
    assert_eq!(table(&c, all).await, was, "identity keys come back too");
    let (p, id) = guarded(&c, "DELETE FROM guard.\"T 1\" WHERE id = 700").await;
    assert_eq!((p.linked[0].cleared, p.lasting), (1, None));
    assert_eq!(table(&c, "SELECT t_id FROM guard.child").await, [["∅"]]);
    undo(&c, id.unwrap()).await;
    assert_eq!(table(&c, "SELECT t_id FROM guard.child").await, [["700"]]);
    assert_eq!(table(&c, all).await, was);

    // Other tables may take part. Three rows meet one row here, and it counts once.
    run(
        &c,
        "t",
        "INSERT INTO guard.child SELECT i, 1 + i % 2 FROM generate_series(10, 15) i",
    )
    .await
    .1
    .unwrap();
    for sql in [
        "UPDATE \"T 1\" x SET n = 'j', amount = 0 FROM child c JOIN \"T 1\" y ON y.id = c.t_id WHERE c.t_id = x.id AND c.id >= 10",
        "WITH hit AS MATERIALIZED (SELECT t_id FROM child WHERE id >= 10) UPDATE \"T 1\" SET n = NULL WHERE id IN (SELECT t_id FROM hit)",
        "DELETE FROM \"T 1\" USING child WHERE child.t_id = \"T 1\".id AND child.id >= 10",
    ] {
        let (p, id) = guarded(&c, sql).await;
        assert_eq!((p.total, p.lasting), (2, None), "{sql}");
        assert_ne!(table(&c, all).await, was);
        undo(&c, id.unwrap()).await;
        assert_eq!(table(&c, all).await, was, "{sql}");
    }

    // A trigger's own work is part of the picture.
    let (p, id) = guarded(&c, "UPDATE stamped SET n = 2").await;
    assert!(p.triggers && p.sheets[0].columns.len() == 2);
    assert_eq!(undo(&c, id.unwrap()).await.differs, ["changed"]);

    // A constraint that waits for the commit is found by the preview.
    let e = c
        .app
        .preview_run(&c.conn, "g", "UPDATE late SET up = 99")
        .await;
    assert_eq!(kind(e), ErrorKind::Query);
    // Rows are not left locked, and the tab is not left in a transaction.
    c.app
        .preview_run(&c.conn, "g", "UPDATE stamped SET n = 3")
        .await
        .unwrap()
        .unwrap();
    run(
        &c,
        "t",
        "SET lock_timeout = '1s'; UPDATE guard.stamped SET n = 4",
    )
    .await
    .1
    .unwrap();
    assert_eq!(table(&c, "SELECT count(*) FROM pg_locks l JOIN pg_class k ON k.oid = l.relation WHERE k.relnamespace = 'guard'::regnamespace AND l.pid <> pg_backend_pid()").await, [["0"]]);

    // Cancelling a slow preview stops it, and nothing stays behind.
    let slow = {
        let (app, conn) = (c.app.clone(), c.conn.clone());
        tokio::spawn(async move {
            app.preview_run(
                &conn,
                "g",
                "UPDATE stamped SET n = (SELECT 5 FROM pg_sleep(20))",
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    let t = Instant::now();
    c.app.cancel("g").await;
    assert_eq!(kind(slow.await.unwrap()), ErrorKind::Cancelled);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    let (_, id) = guarded(&c, "UPDATE stamped SET n = 6").await;
    assert!(id.is_some(), "the tab works after a cancel");
    run(&c, "t", "DROP SCHEMA guard CASCADE").await.1.unwrap();
    clean(&c);
}
