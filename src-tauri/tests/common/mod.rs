// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

#![allow(dead_code)]
use querywell_lib::core::dialect::Dialect;
use querywell_lib::db::Profile;
use querywell_lib::drivers::Target;
use querywell_lib::error::{AppError, ErrorKind};
use querywell_lib::service::App;
use querywell_lib::service::live::NewSecrets;
use querywell_lib::service::run::{Emit, RunEvent, RunOptions, RunSummary, WireCell};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct Ctx {
    pub app: Arc<App>,
    pub dir: tempfile::TempDir,
    pub conn: String,
}

pub fn profile(name: &str, engine: Dialect, target: Target) -> Profile {
    Profile {
        id: String::new(),
        name: name.into(),
        engine,
        color: "blue".into(),
        environment: "development".into(),
        read_only: false,
        target,
        sample: false,
    }
}

pub async fn connect(app: &App, p: Profile, s: NewSecrets) -> String {
    let p = app.save_connection(p, s).unwrap();
    app.connect(&p.id).await.unwrap();
    p.id
}

pub async fn sqlite(schema: &str) -> Ctx {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(schema)
        .unwrap();
    let app = Arc::new(App::open(dir.path().join("app"), "Querywell (tests)").unwrap());
    let conn = connect(&app, at(&path), NewSecrets::default()).await;
    Ctx { app, dir, conn }
}

pub fn at(path: &Path) -> Profile {
    profile(
        "t",
        Dialect::Sqlite,
        Target {
            path: path.display().to_string(),
            ..Default::default()
        },
    )
}

#[derive(Clone, Default)]
pub struct Events(pub Arc<Mutex<Vec<RunEvent>>>);

impl Events {
    pub fn emit(&self) -> Emit {
        let e = self.0.clone();
        Arc::new(move |v| e.lock().unwrap().push(v))
    }
    pub fn results(&self) -> Vec<String> {
        let e = self.0.lock().unwrap();
        e.iter()
            .filter_map(|e| {
                if let RunEvent::ResultStart { result_id, .. } = e {
                    Some(result_id.clone())
                } else {
                    None
                }
            })
            .collect()
    }
    pub fn ends(&self) -> Vec<(usize, String)> {
        let e = self.0.lock().unwrap();
        e.iter()
            .filter_map(|e| {
                if let RunEvent::ResultEnd { rows, state, .. } = e {
                    Some((*rows, format!("{state:?}")))
                } else {
                    None
                }
            })
            .collect()
    }
}

pub async fn run(c: &Ctx, tab: &str, sql: &str) -> (Events, Result<RunSummary, AppError>) {
    let e = Events::default();
    let r = c
        .app
        .run(
            &c.conn,
            tab,
            sql,
            RunOptions {
                confirmed: true,
                ..Default::default()
            },
            e.emit(),
        )
        .await;
    (e, r)
}

/// First result as text, with `∅` for NULL and `kind:` where a cell differs from its column.
pub async fn table(c: &Ctx, sql: &str) -> Vec<Vec<String>> {
    let (e, r) = run(c, "t", sql).await;
    r.unwrap();
    show(c, &e.results()[0], 0, 1000)
}

pub fn show(c: &Ctx, id: &str, start: usize, n: usize) -> Vec<Vec<String>> {
    let cell = |c: WireCell| match c {
        WireCell::Null(()) => "∅".to_string(),
        WireCell::Plain(s) => s,
        WireCell::Detailed { k, v, .. } => format!("{k:?}:{v}"),
    };
    c.app
        .rows(id, start, n)
        .unwrap()
        .into_iter()
        .map(|r| r.into_iter().map(cell).collect())
        .collect()
}

pub fn kind<T>(r: Result<T, AppError>) -> ErrorKind {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.kind,
    }
}

/// Tries a statement, checks that nothing changed, then runs it with that approval.
/// Gives the preview and the id of the kept change.
pub async fn guarded(c: &Ctx, sql: &str) -> (querywell_lib::service::guard::Preview, Option<i64>) {
    let p = c
        .app
        .preview_run(&c.conn, "g", sql)
        .await
        .unwrap()
        .expect("this should be shown first");
    let r = approve(c, sql, &p.id).await;
    (p, r.unwrap())
}

pub async fn approve(c: &Ctx, sql: &str, preview: &str) -> Result<Option<i64>, AppError> {
    let e = Events::default();
    let opts = RunOptions {
        confirmed: true,
        preview: Some(preview.into()),
        ..Default::default()
    };
    c.app.run(&c.conn, "g", sql, opts, e.emit()).await?;
    let e = e.0.lock().unwrap();
    Ok(e.iter().find_map(|e| match e {
        RunEvent::Statement { change, .. } => *change,
        _ => None,
    }))
}

pub async fn undo(c: &Ctx, id: i64) -> querywell_lib::service::guard::Undone {
    let p = c.app.undo_preview(id).await.unwrap();
    assert_eq!(p.skipped, 0);
    c.app.undo_apply(&p.id).await.unwrap()
}
