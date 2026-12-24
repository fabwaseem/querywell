// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Reads PostgreSQL's `EXPLAIN (FORMAT JSON)` into a tree the interface can draw.
use crate::error::{AppError, Result};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub root: Node,
    pub analyzed: bool,
    pub planning_ms: Option<f64>,
    pub execution_ms: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub kind: String,
    pub target: Option<String>,
    pub total_cost: f64,
    pub self_cost: f64,
    pub plan_rows: f64,
    pub actual_rows: Option<f64>,
    pub loops: Option<f64>,
    pub total_ms: Option<f64>,
    pub self_ms: Option<f64>,
    /// This node's own share of the whole plan, by time when measured and by cost otherwise.
    pub share: f64,
    /// How far the row estimate was off, as a factor of at least 1.
    pub misestimate: Option<f64>,
    pub never_ran: bool,
    pub details: Vec<(String, String)>,
    pub children: Vec<Node>,
}

pub fn parse(json: &str) -> Result<Plan> {
    let v: Value = serde_json::from_str(json)?;
    let top = v.get(0).ok_or_else(bad)?;
    let mut root = node(top.get("Plan").ok_or_else(bad)?);
    let analyzed = root.total_ms.is_some();
    let whole = root
        .total_ms
        .filter(|t| *t > 0.0)
        .unwrap_or(root.total_cost);
    share(&mut root, whole, analyzed);
    let ms = |k: &str| top.get(k).and_then(Value::as_f64);
    Ok(Plan {
        root,
        analyzed,
        planning_ms: ms("Planning Time"),
        execution_ms: ms("Execution Time"),
    })
}

fn bad() -> AppError {
    AppError::internal("The server returned a plan Querywell could not read.")
}

fn share(n: &mut Node, whole: f64, analyzed: bool) {
    let own = if analyzed {
        n.self_ms.unwrap_or(0.0)
    } else {
        n.self_cost
    };
    n.share = if whole > 0.0 {
        (own / whole).clamp(0.0, 1.0)
    } else {
        0.0
    };
    for c in &mut n.children {
        share(c, whole, analyzed);
    }
}

const SHOWN_ELSEWHERE: &[&str] = &[
    "Node Type",
    "Plans",
    "Startup Cost",
    "Total Cost",
    "Plan Rows",
    "Plan Width",
    "Actual Rows",
    "Actual Loops",
    "Actual Total Time",
    "Actual Startup Time",
    "Relation Name",
    "Schema",
    "Alias",
    "Parallel Aware",
    "Async Capable",
    "Parent Relationship",
    "Disabled",
    "Index Name",
];

fn node(v: &Value) -> Node {
    let num = |k: &str| v.get(k).and_then(Value::as_f64);
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let children: Vec<Node> = v
        .get("Plans")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(node).collect())
        .unwrap_or_default();
    let loops = num("Actual Loops");
    let total_ms = num("Actual Total Time").map(|t| t * loops.unwrap_or(1.0).max(1.0));
    let total_cost = num("Total Cost").unwrap_or(0.0);
    let kids_ms: f64 = children.iter().filter_map(|c| c.total_ms).sum();
    let kids_cost: f64 = children.iter().map(|c| c.total_cost).sum();
    let (plan_rows, actual_rows) = (num("Plan Rows").unwrap_or(0.0), num("Actual Rows"));
    let never_ran = loops == Some(0.0);
    let details = v
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| !SHOWN_ELSEWHERE.contains(&k.as_str()))
                .filter(|(k, v)| !(k.ends_with("Blocks") && v.as_f64() == Some(0.0)))
                .filter_map(|(k, v)| {
                    let s = match v {
                        Value::String(s) => s.clone(),
                        Value::Array(a) if a.iter().all(Value::is_string) => a
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        Value::Bool(false) | Value::Null => return None,
                        Value::Number(_) | Value::Bool(_) => v.to_string(),
                        _ => return None,
                    };
                    Some((k.clone(), s))
                })
                .collect()
        })
        .unwrap_or_default();
    let target = match (
        text("Relation Name").or_else(|| text("CTE Name")),
        text("Index Name"),
    ) {
        (Some(t), Some(i)) => Some(format!("{t} using {i}")),
        (t, i) => t.or(i),
    };
    Node {
        kind: text("Node Type").unwrap_or_else(|| "Step".into()),
        target,
        total_cost,
        self_cost: (total_cost - kids_cost).max(0.0),
        plan_rows,
        actual_rows,
        loops,
        total_ms,
        self_ms: total_ms.map(|t| (t - kids_ms).max(0.0)),
        share: 0.0,
        misestimate: actual_rows.filter(|_| !never_ran).map(|a| {
            let (a, p) = (a.max(1.0), plan_rows.max(1.0));
            (a / p).max(p / a)
        }),
        never_ran,
        details,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn computes_own_time_and_share() {
        let j = r#"[{"Plan":{"Node Type":"Nested Loop","Total Cost":100,"Plan Rows":10,"Actual Rows":1000,"Actual Loops":1,"Actual Total Time":10.0,
          "Plans":[{"Node Type":"Index Scan","Relation Name":"t","Index Name":"t_pk","Total Cost":40,"Plan Rows":1,"Actual Rows":1,"Actual Loops":4,"Actual Total Time":2.0,"Index Cond":"(id = 1)"},
                   {"Node Type":"Seq Scan","Relation Name":"u","Total Cost":10,"Plan Rows":1,"Actual Rows":0,"Actual Loops":0,"Actual Total Time":0}]},
          "Planning Time":0.5,"Execution Time":11}]"#;
        let p = parse(j).unwrap();
        assert!(p.analyzed);
        assert_eq!(p.root.self_ms, Some(2.0));
        assert_eq!(p.root.misestimate, Some(100.0));
        let c = &p.root.children[0];
        assert_eq!(c.total_ms, Some(8.0));
        assert!((c.share - 0.8).abs() < 1e-9);
        assert_eq!(c.target.as_deref(), Some("t using t_pk"));
        assert_eq!(
            c.details,
            [("Index Cond".to_string(), "(id = 1)".to_string())]
        );
        assert!(p.root.children[1].never_ran);
    }
    #[test]
    fn works_without_analyze() {
        let p =
            parse(r#"[{"Plan":{"Node Type":"Result","Total Cost":0.01,"Plan Rows":1}}]"#).unwrap();
        assert!(!p.analyzed && (p.root.share - 1.0).abs() < 1e-9);
        assert!(parse("[]").is_err());
    }
}
