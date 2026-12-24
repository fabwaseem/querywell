// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Dialect } from "@/lib/ipc";
import type { Prefs } from "@/lib/store";

const languages = { sqlite: "sqlite", postgres: "postgresql", mysql: "mysql", mssql: "transactsql" } as const;

/** Loaded on first use, because the formatter is large. */
export async function formatSql(text: string, d: Dialect, keywordCase: Prefs["keywordCase"]) {
  const { format } = await import("sql-formatter");
  return format(text, { language: languages[d], keywordCase, tabWidth: 2, linesBetweenQueries: 1 });
}
