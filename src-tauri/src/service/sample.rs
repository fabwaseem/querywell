// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! A small, clearly labelled SQLite database so the app is useful before anyone connects.
use super::App;
use crate::core::dialect::Dialect;
use crate::db::Profile;
use crate::drivers::Target;
use crate::error::Result;
use rusqlite::{Connection, params};
use std::path::Path;

pub const NAME: &str = "Harbour Supply (sample)";

/// A tiny repeatable generator, so the sample is the same on every PC.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.next(from.len() as u64) as usize]
    }
}

pub fn build(path: &Path) -> Result<()> {
    let part = path.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut c = Connection::open(&part)?;
    c.execute_batch(
        "PRAGMA journal_mode = OFF;
CREATE TABLE regions (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);
CREATE TABLE customers (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT UNIQUE,
  city TEXT,
  region_id INTEGER NOT NULL REFERENCES regions (id),
  credit_limit DECIMAL(12, 2),
  notes TEXT,
  joined_on DATE NOT NULL,
  active BOOLEAN NOT NULL DEFAULT 1
);
CREATE TABLE suppliers (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  contact JSON
);
CREATE TABLE products (
  id INTEGER PRIMARY KEY,
  sku TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  supplier_id INTEGER REFERENCES suppliers (id),
  unit_price DECIMAL(10, 2) NOT NULL CHECK (unit_price >= 0),
  in_stock INTEGER NOT NULL DEFAULT 0,
  attributes JSON,
  barcode BLOB
);
CREATE TABLE orders (
  id INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customers (id),
  placed_at DATETIME NOT NULL,
  status TEXT NOT NULL,
  shipped_at DATETIME
);
CREATE TABLE order_items (
  order_id INTEGER NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
  line INTEGER NOT NULL,
  product_id INTEGER NOT NULL REFERENCES products (id),
  quantity INTEGER NOT NULL,
  unit_price DECIMAL(10, 2) NOT NULL,
  PRIMARY KEY (order_id, line)
) WITHOUT ROWID;
CREATE TABLE payments (
  id INTEGER PRIMARY KEY,
  order_id INTEGER NOT NULL REFERENCES orders (id),
  amount DECIMAL(12, 2) NOT NULL,
  method TEXT NOT NULL,
  paid_at DATETIME NOT NULL
);
CREATE INDEX orders_customer ON orders (customer_id, placed_at);
CREATE INDEX items_product ON order_items (product_id);
CREATE INDEX orders_open ON orders (placed_at) WHERE shipped_at IS NULL;
CREATE VIEW order_totals AS
SELECT
  o.id,
  c.name AS customer,
  o.placed_at,
  o.status,
  count(*) AS lines,
  round(sum(i.quantity * i.unit_price), 2) AS total
FROM orders o
JOIN customers c ON c.id = o.customer_id
JOIN order_items i ON i.order_id = o.id
GROUP BY o.id;",
    )?;
    let mut r = Lcg(20_261_224);
    let tx = c.transaction()?;
    {
        for (i, n) in ["North Coast", "Lowlands", "Islands", "Eastern Ports"]
            .iter()
            .enumerate()
        {
            tx.execute("INSERT INTO regions VALUES (?1, ?2)", params![i + 1, n])?;
        }
        let first = [
            "Anneke", "Tomasz", "Leila", "Bram", "Ingrid", "Samuel", "Noor", "Piet", "Hana",
            "Mateo", "Freya", "Callum",
        ];
        let last = [
            "Visser",
            "Kowalski",
            "Haddad",
            "Moen",
            "Okafor",
            "Bakker",
            "Lindqvist",
            "Ferreira",
            "Doyle",
            "Sato",
        ];
        let trade = [
            "Chandlery",
            "Boatworks",
            "Marine",
            "Sailmakers",
            "Rigging",
            "Fisheries",
        ];
        let city = [
            "Leith",
            "Bergen",
            "Rotterdam",
            "Gdynia",
            "Aarhus",
            "Galway",
            "Ostend",
        ];
        for i in 1..=640u64 {
            let (f, l) = (r.pick(&first), r.pick(&last));
            let email = (r.next(12) > 0)
                .then(|| format!("{}.{}{i}@example.com", f.to_lowercase(), l.to_lowercase()));
            let credit = (r.next(6) > 0).then(|| (r.next(400) + 5) as f64 * 50.0);
            // Some notes are empty and some are missing, which are different things.
            let notes = match r.next(5) {
                0 => Some("Deliver to the slipway gate before 07:30."),
                1 => Some(""),
                _ => None,
            };
            tx.execute(
                "INSERT INTO customers VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    i,
                    format!("{l} {}", r.pick(&trade)),
                    email,
                    r.pick(&city),
                    r.next(4) + 1,
                    credit,
                    notes,
                    format!(
                        "20{:02}-{:02}-{:02}",
                        16 + r.next(10),
                        1 + r.next(12),
                        1 + r.next(28)
                    ),
                    r.next(9) > 0
                ],
            )?;
        }
        for (i, n) in [
            "Norsk Tauverk",
            "Clyde Brass",
            "Delta Coatings",
            "Iron & Oakum",
            "Baltic Canvas",
        ]
        .iter()
        .enumerate()
        {
            tx.execute(
                "INSERT INTO suppliers VALUES (?1, ?2, ?3)",
                params![
                    i + 1,
                    n,
                    format!(
                        "{{\"phone\": \"+00 555 01{:02}\", \"terms\": {{\"days\": {}}}}}",
                        i * 7,
                        14 + i * 7
                    )
                ],
            )?;
        }
        let what = [
            "Mooring line",
            "Brass cleat",
            "Deck varnish",
            "Snatch block",
            "Canvas roll",
            "Anchor shackle",
            "Fender",
            "Bilge pump",
            "Running light",
            "Caulking cotton",
        ];
        for i in 1..=180u64 {
            let name = format!("{} {} mm", r.pick(&what), 4 + r.next(40) * 2);
            tx.execute(
                "INSERT INTO products VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    i,
                    format!("HS-{:05}", i * 37),
                    name,
                    (r.next(15) > 0).then(|| r.next(5) + 1),
                    (r.next(24_000) + 150) as f64 / 100.0,
                    r.next(900),
                    format!(
                        "{{\"weight_g\": {}, \"tags\": [\"{}\", \"stock\"]}}",
                        40 + r.next(9000),
                        r.pick(&["steel", "natural", "marine grade"])
                    ),
                    (0..8).map(|_| r.next(256) as u8).collect::<Vec<_>>()
                ],
            )?;
        }
        let status = [
            "delivered",
            "delivered",
            "delivered",
            "shipped",
            "packed",
            "cancelled",
        ];
        let mut order = tx.prepare("INSERT INTO orders VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut item = tx.prepare("INSERT INTO order_items VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut pay = tx.prepare("INSERT INTO payments VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for i in 1..=12_000u64 {
            let (y, m, d) = (2023 + i / 4001, 1 + (i % 4001) / 334, 1 + r.next(28));
            let at = format!(
                "{y}-{m:02}-{d:02} {:02}:{:02}:{:02}",
                7 + r.next(11),
                r.next(60),
                r.next(60)
            );
            let s = r.pick(&status);
            let shipped =
                matches!(s, "delivered" | "shipped").then(|| format!("{y}-{m:02}-{d:02} 18:00:00"));
            order.execute(params![i, r.next(640) + 1, at, s, shipped])?;
            let mut total = 0;
            for line in 1..=(1 + r.next(6)) {
                let (q, cents) = (1 + r.next(24), r.next(24_000) + 150);
                total += q * cents;
                item.execute(params![i, line, r.next(180) + 1, q, cents as f64 / 100.0])?;
            }
            if s != "cancelled" {
                pay.execute(params![
                    i,
                    i,
                    total as f64 / 100.0,
                    r.pick(&["bank transfer", "card", "account"]),
                    at
                ])?;
            }
        }
    }
    tx.commit()?;
    c.execute_batch("ANALYZE")?;
    drop(c);
    std::fs::rename(&part, path)?;
    Ok(())
}

impl App {
    /// Creates the sample, or returns the one that is already there.
    pub fn create_sample(&self) -> Result<Profile> {
        let path = self.dir.join("harbour-supply-sample.db");
        if !path.exists() {
            build(&path)?;
        }
        if let Some(p) = self.db.profiles()?.into_iter().find(|p| p.sample) {
            return Ok(p);
        }
        let p = Profile {
            id: super::new_id(),
            name: NAME.into(),
            engine: Dialect::Sqlite,
            color: "teal".into(),
            environment: "development".into(),
            read_only: false,
            target: Target {
                path: path.to_string_lossy().into_owned(),
                ..Default::default()
            },
            sample: true,
        };
        self.db.save_profile(&p)?;
        Ok(p)
    }
}
