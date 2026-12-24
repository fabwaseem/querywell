// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Optional text-to-SQL. It sends table and column names plus the user's question, never
//! rows, and only when the user presses the button. The answer goes to the editor, unrun.
use super::{App, vault};
use crate::core::dialect::Dialect;
use crate::drivers::catalog::Catalog;
use crate::error::{AppError, ErrorKind, Result};
use async_recursion::async_recursion as boxed;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::time::Duration;

pub const CLAUDE_MODEL: &str = "claude-opus-5-6";
const MAX_SCHEMA: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Anthropic,
    /// Any server that speaks the OpenAI chat format, including local ones.
    Compatible,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub provider: Provider,
    pub model: String,
    /// Used by `Compatible`, such as `http://localhost:11434/v1`.
    #[serde(default)]
    pub base_url: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: Provider::Anthropic,
            model: CLAUDE_MODEL.into(),
            base_url: String::new(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub settings: AiSettings,
    pub has_key: bool,
    /// Where the question and schema would go.
    pub destination: String,
}

const SETTING: &str = "ai";

fn vault_key(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "ai:anthropic",
        Provider::Compatible => "ai:compatible",
    }
}

/// The only thing that is ever sent about the database.
pub fn describe(cat: &Catalog, tables: &[(String, String)]) -> String {
    let wanted =
        |s: &str, t: &str| tables.is_empty() || tables.iter().any(|(a, b)| a == s && b == t);
    let mut out = String::new();
    for s in &cat.schemas {
        for t in s.tables.iter().filter(|t| wanted(&s.name, &t.name)) {
            let cols: Vec<String> = t
                .columns
                .iter()
                .map(|c| {
                    format!(
                        "{} {}{}",
                        c.name,
                        c.type_name,
                        if c.pk > 0 { " primary key" } else { "" }
                    )
                })
                .collect();
            let _ = writeln!(
                out,
                "{} {}.{} ({})",
                t.kind,
                s.name,
                t.name,
                cols.join(", ")
            );
        }
    }
    for f in cat
        .foreign_keys
        .iter()
        .filter(|f| wanted(&f.schema, &f.table) && wanted(&f.ref_schema, &f.ref_table))
    {
        let _ = writeln!(
            out,
            "foreign key {}.{} ({}) references {}.{} ({})",
            f.schema,
            f.table,
            f.columns.join(", "),
            f.ref_schema,
            f.ref_table,
            f.ref_columns.join(", ")
        );
    }
    out
}

fn system(d: Dialect) -> String {
    let name = match d {
        Dialect::Sqlite => "SQLite",
        Dialect::Postgres => "PostgreSQL",
        Dialect::Mysql => "MySQL",
        Dialect::Mssql => "SQL Server (T-SQL)",
    };
    format!(
        "You write {name} queries. The user gives a database schema and a request. Reply with one SQL \
         statement in a single ```sql code block and nothing else. Use only tables and columns from the \
         schema, and quote identifiers when {name} needs it. Prefer a read-only SELECT unless the request \
         clearly asks to change data. If the schema cannot answer the request, reply with a SQL comment in \
         the code block that says what is missing."
    )
}

/// Takes the SQL out of the reply. A reply without a code block is used whole.
fn extract(reply: &str) -> String {
    let Some(open) = reply.find("```") else {
        return reply.trim().to_string();
    };
    let rest = &reply[open + 3..];
    let body = rest.find('\n').map_or(rest, |i| &rest[i + 1..]);
    body[..body.find("```").unwrap_or(body.len())]
        .trim()
        .to_string()
}

fn network(message: impl Into<String>) -> AppError {
    AppError::new(ErrorKind::Network, message)
}

fn by_status(status: u16, detail: String) -> AppError {
    match status {
        401 | 403 => network("The provider rejected your API key.")
            .hint("Check the key in Settings, under SQL assistant."),
        404 => network("The provider does not know that model or address.")
            .hint("Check the model name and address in Settings."),
        429 => network("The provider is limiting your requests.")
            .hint("Wait a moment, or check your plan's limits."),
        400 | 413 => network("The provider refused the request.")
            .hint("Choose fewer tables, then try again."),
        _ => network("The provider had a problem.").hint("Try again in a minute."),
    }
    .detail(detail)
}

impl App {
    fn ai_settings(&self) -> Result<AiSettings> {
        Ok(match self.db.setting(SETTING)? {
            Some(s) => serde_json::from_str(&s).unwrap_or_default(),
            None => AiSettings::default(),
        })
    }

    pub fn ai_status(&self) -> Result<AiStatus> {
        let settings = self.ai_settings()?;
        let has_key = self.vault.get(vault_key(settings.provider))?.is_some();
        let destination = match settings.provider {
            Provider::Anthropic => "api.anthropic.com".into(),
            Provider::Compatible => settings.base_url.clone(),
        };
        Ok(AiStatus {
            settings,
            has_key,
            destination,
        })
    }

    pub fn set_ai(&self, settings: AiSettings, key: Option<String>) -> Result<()> {
        if settings.provider == Provider::Compatible {
            let u = reqwest::Url::parse(&settings.base_url).map_err(|e| {
                AppError::input("That address is not valid.")
                    .hint("Use one like http://localhost:11434/v1.")
                    .detail(e)
            })?;
            let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
            if u.scheme() != "https" && !local {
                return Err(AppError::input("The address must start with https.")
                    .hint("Plain http is allowed only for a server on this computer."));
            }
        }
        if settings.model.trim().is_empty() {
            return Err(AppError::input("Enter a model name."));
        }
        if let Some(k) = key {
            self.vault.set(vault_key(settings.provider), k.trim())?;
        }
        self.db
            .set_setting(SETTING, Some(&serde_json::to_string(&settings)?))
    }

    /// Exactly the schema text a request would contain.
    #[boxed]
    pub async fn ai_preview(
        &self,
        connection: &str,
        tables: &[(String, String)],
    ) -> Result<String> {
        Ok(describe(
            &*self.live(connection)?.catalog(false).await?,
            tables,
        ))
    }

    #[boxed]
    pub async fn ai_generate(
        &self,
        connection: &str,
        question: &str,
        tables: &[(String, String)],
    ) -> Result<String> {
        if question.trim().is_empty() {
            return Err(AppError::input("Describe the query you want first."));
        }
        let live = self.live(connection)?;
        let schema = describe(&*live.catalog(false).await?, tables);
        if schema.len() > MAX_SCHEMA {
            return Err(AppError::input("This schema is too large to send whole.")
                .hint("Choose the tables your question is about."));
        }
        let settings = self.ai_settings()?;
        let key = self.vault.get(vault_key(settings.provider))?;
        let prompt = format!("Schema:\n{schema}\nRequest: {}", question.trim());
        let reply = match settings.provider {
            Provider::Anthropic => {
                let key = key.ok_or_else(|| {
                    network("Add your Anthropic API key first.")
                        .hint("Open Settings, then SQL assistant.")
                })?;
                anthropic(&key, &settings.model, &system(live.dialect()), &prompt).await?
            }
            Provider::Compatible => {
                compatible(key, &settings, &system(live.dialect()), &prompt).await?
            }
        };
        let sql = extract(&reply);
        if sql.is_empty() {
            return Err(network("The model sent back an empty answer.")
                .hint("Rephrase the request and try again."));
        }
        Ok(sql)
    }
}

async fn anthropic(key: &str, model: &str, system: &str, prompt: &str) -> Result<String> {
    use anthropic::types::beta::messages::{
        BetaFallbacksParam, BetaMessageParam, BetaStopReason, MessageCreateParams,
    };
    let client = anthropic::Client::new(key).map_err(|e| {
        network("That API key cannot be used.")
            .hint("Check the key in Settings, under SQL assistant.")
            .detail(e)
    })?;
    let mut params =
        MessageCreateParams::new(model, [BetaMessageParam::user(prompt)], 16_000).system(system);
    // Lets the service answer with another model if a safety filter misfires on a schema.
    // Haiku has no fallback, so it is left out there.
    if !model.contains("haiku") {
        params = params
            .add_beta("server-side-fallback-2026-07-01")
            .fallbacks(BetaFallbacksParam::Default);
    }
    let message = client
        .beta()
        .messages()
        .create(params)
        .await
        .map_err(|e| match &e {
            anthropic::CallError::Api(a) => by_status(a.status().as_u16(), e.to_string()),
            _ => network("Anthropic could not be reached.")
                .hint("Check your internet connection and try again.")
                .detail(&e),
        })?;
    match message.stop_reason {
        Some(BetaStopReason::Refusal) => {
            Err(network("The model declined this request.").hint("Rephrase it and try again."))
        }
        Some(BetaStopReason::MaxTokens) => {
            Err(network("The answer was cut off.").hint("Ask for something smaller."))
        }
        _ => Ok(message.text()),
    }
}

async fn compatible(
    key: Option<vault::Secret>,
    s: &AiSettings,
    system: &str,
    prompt: &str,
) -> Result<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| network("The request could not be prepared.").detail(e))?;
    let mut req = client.post(format!("{}/chat/completions", s.base_url.trim_end_matches('/'))).json(&serde_json::json!({
        "model": s.model,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
    }));
    if let Some(k) = key {
        req = req.bearer_auth(k.as_str());
    }
    let unreachable = |e: reqwest::Error| {
        network(format!("{} could not be reached.", s.base_url))
            .hint("Check that the server is running.")
            .detail(e)
    };
    let res = req.send().await.map_err(unreachable)?;
    let status = res.status();
    let body = res.text().await.map_err(unreachable)?;
    if !status.is_success() {
        return Err(by_status(status.as_u16(), body.chars().take(500).collect()));
    }
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| network("The server's answer could not be read.").detail(e))?;
    v["choices"][0]["message"]["content"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            network("The server's answer had no text in it.")
                .hint("Check the model name in Settings.")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn takes_sql_from_a_reply() {
        assert_eq!(extract("Here:\n```sql\nSELECT 1;\n```\nDone"), "SELECT 1;");
        assert_eq!(extract("SELECT 2"), "SELECT 2");
        assert_eq!(extract("```\nSELECT 3"), "SELECT 3");
    }
}
