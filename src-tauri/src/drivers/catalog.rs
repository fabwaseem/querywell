// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Reads the structure of a database: tables, columns, keys, indexes and DDL.
use super::{Driver, query};
use crate::core::dialect::Dialect;
use crate::core::literal;
use crate::error::{AppError, Result};
use async_recursion::async_recursion as boxed;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub default_schema: String,
    pub schemas: Vec<Schema>,
    pub foreign_keys: Vec<ForeignKey>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    pub name: String,
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub name: String,
    /// `table`, `view` or `matview`.
    pub kind: String,
    /// The server's own estimate, when it keeps one.
    pub rows: Option<String>,
    pub columns: Vec<TableColumn>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableColumn {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default: Option<String>,
    /// Position in the primary key, from 1. Zero when not part of it.
    pub pk: u32,
    pub generated: bool,
    /// `ALWAYS` or `BY DEFAULT` when the server numbers new rows itself.
    pub identity: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    pub name: String,
    pub schema: String,
    pub table: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    /// `CASCADE`, `SET NULL`, `SET DEFAULT`, `NO ACTION` or `RESTRICT`.
    pub on_delete: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub primary: bool,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Constraint {
    pub name: String,
    pub kind: String,
    pub definition: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub indexes: Vec<Index>,
    pub constraints: Vec<Constraint>,
    pub ddl: String,
    /// True when Querywell wrote the DDL from the catalogue rather than reading it.
    pub ddl_rebuilt: bool,
}

type Rows = Vec<Vec<Option<String>>>;

fn s(row: &[Option<String>], i: usize) -> String {
    row.get(i).cloned().flatten().unwrap_or_default()
}
fn yes(row: &[Option<String>], i: usize) -> bool {
    matches!(s(row, i).as_str(), "1" | "true" | "t" | "YES")
}

/// Rows: schema, table, kind, estimate, column, type, nullable, default, pk, generated, identity.
fn assemble(rows: Rows) -> Vec<Schema> {
    let mut out: BTreeMap<String, Vec<Table>> = BTreeMap::new();
    for r in rows {
        let tables = out.entry(s(&r, 0)).or_default();
        let name = s(&r, 1);
        if tables.last().is_none_or(|t| t.name != name) {
            tables.push(Table {
                name,
                kind: s(&r, 2),
                rows: r[3].clone(),
                columns: vec![],
            });
        }
        if let (Some(t), Some(Some(col))) = (tables.last_mut(), r.get(4)) {
            t.columns.push(TableColumn {
                name: col.clone(),
                type_name: s(&r, 5),
                nullable: yes(&r, 6),
                default: r[7].clone(),
                pk: s(&r, 8).parse().unwrap_or(0),
                generated: yes(&r, 9),
                identity: r.get(10).cloned().flatten(),
            });
        }
    }
    out.into_iter()
        .map(|(name, tables)| Schema { name, tables })
        .collect()
}

/// Rows: name, schema, table, column, ref schema, ref table, ref column, on delete; ordered by position.
fn foreign_keys(rows: Rows) -> Vec<ForeignKey> {
    let mut out: Vec<ForeignKey> = Vec::new();
    for r in rows {
        let (name, schema, table) = (s(&r, 0), s(&r, 1), s(&r, 2));
        let same = |f: &ForeignKey| f.name == name && f.schema == schema && f.table == table;
        if !out.last().is_some_and(same) {
            out.push(ForeignKey {
                name,
                schema,
                table,
                ref_schema: s(&r, 4),
                ref_table: s(&r, 5),
                on_delete: s(&r, 7).replace('_', " "),
                ..Default::default()
            });
        }
        if let Some(f) = out.last_mut() {
            f.columns.push(s(&r, 3));
            f.ref_columns.push(s(&r, 6));
        }
    }
    out
}

/// Rows: name, column, unique, primary, note; ordered by position.
fn indexes(rows: Rows) -> Vec<Index> {
    let mut out: Vec<Index> = Vec::new();
    for r in rows {
        let name = s(&r, 0);
        if out.last().is_none_or(|i| i.name != name) {
            out.push(Index {
                name,
                unique: yes(&r, 2),
                primary: yes(&r, 3),
                note: s(&r, 4),
                columns: vec![],
            });
        }
        if let Some(i) = out.last_mut() {
            i.columns.push(s(&r, 1));
        }
    }
    out
}

#[boxed]
pub async fn load(d: &mut dyn Driver) -> Result<Catalog> {
    match d.dialect() {
        Dialect::Sqlite => sqlite(d).await,
        Dialect::Postgres => Ok(Catalog {
            default_schema: first(query(d, "SELECT current_schema()").await?),
            schemas: assemble(query(d, PG_COLUMNS).await?),
            foreign_keys: foreign_keys(query(d, PG_KEYS).await?),
        }),
        Dialect::Mysql => Ok(Catalog {
            default_schema: first(query(d, "SELECT DATABASE()").await?),
            schemas: {
                let tables = query(d, MY_TABLES).await?;
                let columns = query(d, MY_COLUMNS).await?;
                assemble(join_my(tables, columns, &query(d, MY_PRIMARY).await?))
            },
            foreign_keys: {
                let mut keys = query(d, MY_KEYS).await?;
                let of = |r: &[Option<String>]| (s(r, 0), s(r, 1), s(r, 2));
                let rules: HashMap<_, _> = query(d, MY_RULES)
                    .await?
                    .iter()
                    .map(|r| (of(r), s(r, 3)))
                    .collect();
                for k in &mut keys {
                    let rule = rules.get(&of(k)).cloned();
                    k.push(rule);
                }
                foreign_keys(keys)
            },
        }),
        Dialect::Mssql => Ok(Catalog {
            default_schema: first(query(d, "SELECT SCHEMA_NAME()").await?),
            schemas: assemble(query(d, MS_COLUMNS).await?),
            foreign_keys: foreign_keys(query(d, MS_KEYS).await?),
        }),
    }
}

fn first(rows: Rows) -> String {
    rows.into_iter()
        .flatten()
        .flatten()
        .next()
        .unwrap_or_default()
}

#[boxed]
pub async fn detail(
    d: &mut dyn Driver,
    cat: &Catalog,
    schema: &str,
    table: &str,
) -> Result<Detail> {
    let t = cat
        .schemas
        .iter()
        .find(|s| s.name == schema)
        .and_then(|s| s.tables.iter().find(|t| t.name == table))
        .ok_or_else(|| {
            AppError::input("That table is not in the schema any more.")
                .hint("Refresh the schema list.")
        })?
        .clone();
    let dialect = d.dialect();
    let (sl, tl) = (
        literal::string(dialect, schema)?,
        literal::string(dialect, table)?,
    );
    let mut out = Detail::default();
    match dialect {
        Dialect::Sqlite => {
            out.indexes = indexes(
                query(
                    d,
                    &format!(
                        "SELECT l.name, coalesce(x.name, '(expression)'), l.\"unique\", l.origin = 'pk', \
                         CASE WHEN l.partial THEN 'partial' ELSE '' END \
                         FROM pragma_index_list({tl}) l, pragma_index_xinfo(l.name) x \
                         WHERE x.key = 1 ORDER BY l.seq, x.seqno"
                    ),
                )
                .await?,
            );
            let sql = query(
                d,
                &format!(
                    "SELECT sql FROM sqlite_schema WHERE tbl_name = {tl} AND sql IS NOT NULL \
                     ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'view' THEN 0 WHEN 'index' THEN 1 ELSE 2 END, name"
                ),
            )
            .await?;
            out.ddl = sql
                .iter()
                .map(|r| format!("{};", s(r, 0)))
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        Dialect::Postgres => {
            let oid = format!(
                "(SELECT c.oid FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = {sl} AND c.relname = {tl})"
            );
            out.indexes = indexes(
                query(
                    d,
                    &format!(
                        "SELECT ic.relname, pg_get_indexdef(i.indexrelid, k.n::int, true), i.indisunique, i.indisprimary, \
                         am.amname || CASE WHEN i.indpred IS NULL THEN '' ELSE ', partial' END \
                         FROM pg_index i JOIN pg_class ic ON ic.oid = i.indexrelid JOIN pg_am am ON am.oid = ic.relam, \
                         generate_series(1, i.indnkeyatts) k(n) WHERE i.indrelid = {oid} \
                         ORDER BY i.indisprimary DESC, ic.relname, k.n"
                    ),
                )
                .await?,
            );
            out.constraints = constraints(
                query(
                    d,
                    &format!(
                        "SELECT conname, CASE contype WHEN 'p' THEN 'Primary key' WHEN 'f' THEN 'Foreign key' \
                         WHEN 'u' THEN 'Unique' WHEN 'c' THEN 'Check' WHEN 'x' THEN 'Exclusion' ELSE 'Not null' END, \
                         pg_get_constraintdef(oid, true) FROM pg_constraint WHERE conrelid = {oid} AND contype <> 'n' \
                         ORDER BY array_position(ARRAY['p','f','u','c','x'], contype::text), conname"
                    ),
                )
                .await?,
            );
            if t.kind == "table" {
                out.ddl_rebuilt = true;
                out.ddl = rebuild(dialect, schema, &t, &out.constraints);
                let extra = query(
                    d,
                    &format!(
                        "SELECT pg_get_indexdef(i.indexrelid) FROM pg_index i WHERE i.indrelid = {oid} \
                         AND NOT EXISTS (SELECT 1 FROM pg_constraint c WHERE c.conindid = i.indexrelid AND c.conrelid = i.indrelid) \
                         ORDER BY 1"
                    ),
                )
                .await?;
                for r in extra {
                    out.ddl.push_str(&format!("\n\n{};", s(&r, 0)));
                }
            } else {
                let body = first(query(d, &format!("SELECT pg_get_viewdef({oid}, true)")).await?);
                let what = if t.kind == "matview" {
                    "MATERIALIZED VIEW"
                } else {
                    "VIEW"
                };
                out.ddl = format!(
                    "CREATE {what} {} AS\n{body}",
                    dialect.qualify(schema, table)
                );
            }
        }
        Dialect::Mysql => {
            out.indexes = indexes(
                query(
                    d,
                    &format!(
                        "SELECT index_name, coalesce(column_name, '(expression)'), non_unique = 0, index_name = 'PRIMARY', \
                         lower(index_type) FROM information_schema.statistics WHERE table_schema = {sl} AND table_name = {tl} \
                         ORDER BY index_name <> 'PRIMARY', index_name, seq_in_index"
                    ),
                )
                .await?,
            );
            let q = dialect.qualify(schema, table);
            let what = if t.kind == "table" { "TABLE" } else { "VIEW" };
            let r = query(d, &format!("SHOW CREATE {what} {q}")).await?;
            out.ddl = r
                .first()
                .map(|r| format!("{};", s(r, 1)))
                .unwrap_or_default();
            // The server leaves the database out for tables, so a dump would land anywhere.
            let bare = format!("CREATE TABLE {} ", dialect.quote_ident(table));
            if let Some(rest) = out.ddl.strip_prefix(&bare) {
                out.ddl = format!("CREATE TABLE {q} {rest}");
            }
        }
        Dialect::Mssql => {
            let oid = format!(
                "OBJECT_ID({})",
                literal::string(dialect, &dialect.qualify(schema, table))?
            );
            out.indexes = indexes(
                query(
                    d,
                    &format!(
                        "SELECT i.name, c.name, i.is_unique, i.is_primary_key, lower(i.type_desc) FROM sys.indexes i \
                         JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
                         JOIN sys.columns c ON c.object_id = i.object_id AND c.column_id = ic.column_id \
                         WHERE i.object_id = {oid} AND i.name IS NOT NULL AND ic.is_included_column = 0 \
                         ORDER BY i.is_primary_key DESC, i.name, ic.key_ordinal"
                    ),
                )
                .await?,
            );
            out.constraints = constraints(
                query(
                    d,
                    &format!(
                        "SELECT name, 'Check', 'CHECK ' + definition FROM sys.check_constraints WHERE parent_object_id = {oid}"
                    ),
                )
                .await?,
            );
            for i in &out.indexes {
                if i.primary {
                    let cols = list(dialect, &i.columns);
                    out.constraints.insert(
                        0,
                        Constraint {
                            name: i.name.clone(),
                            kind: "Primary key".into(),
                            definition: format!("PRIMARY KEY ({cols})"),
                        },
                    );
                }
            }
            if t.kind == "table" {
                out.constraints
                    .extend(from_foreign_keys(dialect, cat, schema, table));
                out.ddl_rebuilt = true;
                out.ddl = rebuild(dialect, schema, &t, &out.constraints);
                for i in out.indexes.iter().filter(|i| !i.primary) {
                    out.ddl.push_str(&format!(
                        "\n\nCREATE {}INDEX {} ON {} ({});",
                        if i.unique { "UNIQUE " } else { "" },
                        dialect.quote_ident(&i.name),
                        dialect.qualify(schema, table),
                        list(dialect, &i.columns)
                    ));
                }
            } else {
                out.ddl = first(query(d, &format!("SELECT OBJECT_DEFINITION({oid})")).await?);
            }
            return Ok(out);
        }
    }
    if matches!(dialect, Dialect::Sqlite | Dialect::Mysql) {
        let mut pk: Vec<_> = t.columns.iter().filter(|c| c.pk > 0).collect();
        pk.sort_by_key(|c| c.pk);
        if !pk.is_empty() {
            let names: Vec<_> = pk.iter().map(|c| c.name.clone()).collect();
            out.constraints.push(Constraint {
                name: "PRIMARY".into(),
                kind: "Primary key".into(),
                definition: format!("PRIMARY KEY ({})", list(dialect, &names)),
            });
        }
        out.constraints
            .extend(from_foreign_keys(dialect, cat, schema, table));
    }
    Ok(out)
}

fn list(d: Dialect, names: &[String]) -> String {
    names
        .iter()
        .map(|n| d.quote_ident(n))
        .collect::<Vec<_>>()
        .join(", ")
}

fn from_foreign_keys(d: Dialect, cat: &Catalog, schema: &str, table: &str) -> Vec<Constraint> {
    cat.foreign_keys
        .iter()
        .filter(|f| f.schema == schema && f.table == table)
        .map(|f| Constraint {
            name: f.name.clone(),
            kind: "Foreign key".into(),
            definition: format!(
                "FOREIGN KEY ({}) REFERENCES {} ({})",
                list(d, &f.columns),
                d.qualify(&f.ref_schema, &f.ref_table),
                list(d, &f.ref_columns)
            ),
        })
        .collect()
}

fn constraints(rows: Rows) -> Vec<Constraint> {
    rows.iter()
        .map(|r| Constraint {
            name: s(r, 0),
            kind: s(r, 1),
            definition: s(r, 2),
        })
        .collect()
}

fn rebuild(d: Dialect, schema: &str, t: &Table, cons: &[Constraint]) -> String {
    let mut lines: Vec<String> = t
        .columns
        .iter()
        .map(|c| {
            let name = d.quote_ident(&c.name);
            if d == Dialect::Mssql && c.generated && c.identity.is_none() {
                return format!("    {name} AS {}", c.default.as_deref().unwrap_or("NULL"));
            }
            // A sequence the column owns comes back with the shorthand that creates it.
            let serial = c
                .default
                .as_ref()
                .is_some_and(|v| v.starts_with("nextval("));
            let mut l = match c.type_name.as_str() {
                "bigint" if serial => format!("    {name} bigserial"),
                "smallint" if serial => format!("    {name} smallserial"),
                "integer" if serial => format!("    {name} serial"),
                t => format!("    {name} {t}"),
            };
            match (&c.identity, d) {
                (Some(_), Dialect::Mssql) => l.push_str(" IDENTITY(1, 1)"),
                (Some(i), _) => l.push_str(&format!(" GENERATED {i} AS IDENTITY")),
                _ => {}
            }
            match &c.default {
                Some(_) if serial => {}
                Some(v) if c.generated => l.push_str(&format!(" GENERATED ALWAYS AS ({v}) STORED")),
                Some(v) => l.push_str(&format!(" DEFAULT {v}")),
                None => {}
            }
            if !c.nullable {
                l.push_str(" NOT NULL");
            }
            l
        })
        .collect();
    lines.extend(
        cons.iter()
            .map(|c| format!("    CONSTRAINT {} {}", d.quote_ident(&c.name), c.definition)),
    );
    format!(
        "CREATE TABLE {} (\n{}\n);",
        d.qualify(schema, &t.name),
        lines.join(",\n")
    )
}

async fn sqlite(d: &mut dyn Driver) -> Result<Catalog> {
    // table_xinfo also lists generated columns; hidden = 1 marks virtual-table internals.
    let cols = query(
        d,
        "SELECT 'main', t.name, CASE t.type WHEN 'view' THEN 'view' ELSE 'table' END, NULL, \
         c.name, lower(c.type), c.\"notnull\" = 0 AND c.pk = 0, c.dflt_value, c.pk, c.hidden IN (2, 3) \
         FROM sqlite_schema t LEFT JOIN pragma_table_xinfo(t.name) c ON c.hidden <> 1 \
         WHERE t.type IN ('table', 'view') AND t.name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
         ORDER BY t.name, c.cid",
    )
    .await?;
    let keys = query(
        d,
        "SELECT 'fk_' || t.name || '_' || f.id, 'main', t.name, f.\"from\", 'main', f.\"table\", \
         coalesce(f.\"to\", (SELECT p.name FROM pragma_table_info(f.\"table\") p WHERE p.pk = f.seq + 1)), f.on_delete \
         FROM sqlite_schema t, pragma_foreign_key_list(t.name) f WHERE t.type = 'table' \
         ORDER BY t.name, f.id, f.seq",
    )
    .await?;
    Ok(Catalog {
        default_schema: "main".into(),
        schemas: assemble(cols),
        foreign_keys: foreign_keys(keys),
    })
}

const PG_COLUMNS: &str = "SELECT n.nspname, c.relname, \
 CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'matview' ELSE 'table' END, \
 CASE WHEN c.reltuples >= 0 AND c.relkind IN ('r','m','p') THEN c.reltuples::bigint END, \
 a.attname, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull, pg_get_expr(ad.adbin, ad.adrelid), \
 coalesce(array_position(i.indkey::int2[], a.attnum) + 1, 0), \
 a.attgenerated <> '' OR a.attidentity = 'a', \
 CASE a.attidentity WHEN 'a' THEN 'ALWAYS' WHEN 'd' THEN 'BY DEFAULT' END \
 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
 LEFT JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
 LEFT JOIN pg_attrdef ad ON ad.adrelid = c.oid AND ad.adnum = a.attnum \
 LEFT JOIN pg_index i ON i.indrelid = c.oid AND i.indisprimary \
 WHERE c.relkind IN ('r','p','v','m','f') AND n.nspname NOT IN ('pg_catalog','information_schema') \
 AND n.nspname NOT LIKE 'pg\\_toast%' AND n.nspname NOT LIKE 'pg\\_temp%' AND NOT c.relispartition \
 ORDER BY n.nspname, c.relname, a.attnum";

const PG_KEYS: &str = "SELECT k.conname, n.nspname, c.relname, a.attname, rn.nspname, rc.relname, ra.attname, \
 CASE k.confdeltype WHEN 'c' THEN 'CASCADE' WHEN 'n' THEN 'SET NULL' WHEN 'd' THEN 'SET DEFAULT' ELSE 'NO ACTION' END \
 FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
 JOIN pg_class rc ON rc.oid = k.confrelid JOIN pg_namespace rn ON rn.oid = rc.relnamespace \
 CROSS JOIN LATERAL unnest(k.conkey, k.confkey) WITH ORDINALITY u(a, r, pos) \
 JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = u.a \
 JOIN pg_attribute ra ON ra.attrelid = k.confrelid AND ra.attnum = u.r \
 WHERE k.contype = 'f' AND k.conparentid = 0 ORDER BY n.nspname, c.relname, k.conname, u.pos";

// Three plain lists, joined here: MariaDB opens every table again for each joined row.
const MY_TABLES: &str = "SELECT table_schema, table_name, IF(table_type LIKE '%VIEW%', 'view', 'table'), table_rows \
 FROM information_schema.tables WHERE table_schema NOT IN ('mysql','information_schema','performance_schema','sys') \
 ORDER BY table_schema, table_name";
const MY_COLUMNS: &str = "SELECT table_schema, table_name, column_name, column_type, is_nullable, column_default, \
 extra LIKE '%GENERATED%' AND extra NOT LIKE 'DEFAULT_GENERATED%' FROM information_schema.columns \
 WHERE table_schema NOT IN ('mysql','information_schema','performance_schema','sys') \
 ORDER BY table_schema, table_name, ordinal_position";
const MY_PRIMARY: &str = "SELECT table_schema, table_name, column_name, seq_in_index FROM information_schema.statistics \
 WHERE index_name = 'PRIMARY' AND table_schema NOT IN ('mysql','information_schema','performance_schema','sys')";

/// One row for each column, in the shape `assemble` reads.
fn join_my(tables: Rows, columns: Rows, primary: &Rows) -> Rows {
    let key = |r: &[Option<String>], n: usize| (0..n).map(|i| s(r, i)).collect::<Vec<_>>();
    let ranks: HashMap<_, _> = primary.iter().map(|r| (key(r, 3), s(r, 3))).collect();
    let mut by_table: HashMap<_, Rows> = HashMap::new();
    for c in columns {
        by_table.entry(key(&c, 2)).or_default().push(c);
    }
    let mut out = Rows::new();
    for t in tables {
        for c in by_table.remove(&key(&t, 2)).unwrap_or_default() {
            let rank = ranks.get(&key(&c, 3)).cloned();
            let mut row = t.clone();
            row.extend(c[2..6].iter().cloned());
            row.push(Some(rank.unwrap_or_else(|| "0".into())));
            row.push(c[6].clone());
            out.push(row);
        }
    }
    out
}

const MY_RULES: &str = "SELECT constraint_name, constraint_schema, table_name, delete_rule \
 FROM information_schema.referential_constraints WHERE constraint_schema NOT IN ('mysql','sys')";
const MY_KEYS: &str = "SELECT constraint_name, table_schema, table_name, column_name, referenced_table_schema, \
 referenced_table_name, referenced_column_name FROM information_schema.key_column_usage \
 WHERE referenced_table_name IS NOT NULL AND table_schema NOT IN ('mysql','sys') \
 ORDER BY table_schema, table_name, constraint_name, ordinal_position";

const MS_COLUMNS: &str = "SELECT s.name, o.name, CASE o.type WHEN 'V' THEN 'view' ELSE 'table' END, \
 (SELECT sum(p.rows) FROM sys.partitions p WHERE p.object_id = o.object_id AND p.index_id IN (0, 1)), c.name, \
 CASE WHEN ty.name IN ('varchar','char','varbinary','binary') THEN ty.name + '(' + IIF(c.max_length = -1, 'max', CAST(c.max_length AS varchar(10))) + ')' \
 WHEN ty.name IN ('nvarchar','nchar') THEN ty.name + '(' + IIF(c.max_length = -1, 'max', CAST(c.max_length / 2 AS varchar(10))) + ')' \
 WHEN ty.name IN ('decimal','numeric') THEN ty.name + '(' + CAST(c.precision AS varchar(3)) + ', ' + CAST(c.scale AS varchar(3)) + ')' \
 WHEN ty.name IN ('datetime2','datetimeoffset','time') THEN ty.name + '(' + CAST(c.scale AS varchar(3)) + ')' ELSE ty.name END, \
 c.is_nullable, coalesce(cc.definition, dc.definition), \
 coalesce((SELECT ic.key_ordinal FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
 WHERE i.object_id = o.object_id AND i.is_primary_key = 1 AND ic.column_id = c.column_id), 0), \
 CASE WHEN c.is_computed = 1 OR c.is_identity = 1 OR ty.name IN ('timestamp','rowversion') THEN 1 ELSE 0 END, CASE WHEN c.is_identity = 1 THEN 'ALWAYS' END \
 FROM sys.objects o JOIN sys.schemas s ON s.schema_id = o.schema_id JOIN sys.columns c ON c.object_id = o.object_id \
 JOIN sys.types ty ON ty.user_type_id = c.user_type_id \
 LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id \
 LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id \
 WHERE o.type IN ('U','V') AND o.is_ms_shipped = 0 ORDER BY s.name, o.name, c.column_id";

const MS_KEYS: &str = "SELECT f.name, s.name, t.name, c.name, rs.name, rt.name, rc.name, f.delete_referential_action_desc FROM sys.foreign_keys f \
 JOIN sys.foreign_key_columns k ON k.constraint_object_id = f.object_id \
 JOIN sys.tables t ON t.object_id = f.parent_object_id JOIN sys.schemas s ON s.schema_id = t.schema_id \
 JOIN sys.columns c ON c.object_id = t.object_id AND c.column_id = k.parent_column_id \
 JOIN sys.tables rt ON rt.object_id = f.referenced_object_id JOIN sys.schemas rs ON rs.schema_id = rt.schema_id \
 JOIN sys.columns rc ON rc.object_id = rt.object_id AND rc.column_id = k.referenced_column_id \
 ORDER BY s.name, t.name, f.name, k.constraint_column_id";

/// Columns that identify one row: the primary key, or a unique index over required columns.
pub fn row_key(table: &Table, detail: Option<&Detail>) -> Vec<String> {
    let mut pk: Vec<_> = table.columns.iter().filter(|c| c.pk > 0).collect();
    pk.sort_by_key(|c| c.pk);
    if !pk.is_empty() {
        return pk.into_iter().map(|c| c.name.clone()).collect();
    }
    let required: HashMap<&str, bool> = table
        .columns
        .iter()
        .map(|c| (c.name.as_str(), !c.nullable))
        .collect();
    detail
        .into_iter()
        .flat_map(|d| &d.indexes)
        .find(|i| {
            i.unique
                && !i.note.contains("partial")
                && i.columns
                    .iter()
                    .all(|c| required.get(c.trim_matches('"')) == Some(&true))
        })
        .map(|i| {
            i.columns
                .iter()
                .map(|c| c.trim_matches('"').to_string())
                .collect()
        })
        .unwrap_or_default()
}
