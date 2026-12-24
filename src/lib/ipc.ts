// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { Channel, invoke } from "@tauri-apps/api/core";

export type Dialect = "sqlite" | "postgres" | "mysql" | "mssql";
export type Kind =
  | "null"
  | "text"
  | "int"
  | "real"
  | "decimal"
  | "bool"
  | "binary"
  | "json"
  | "date"
  | "time"
  | "datetime"
  | "uuid"
  | "other";
export type ErrorKind =
  | "connect"
  | "auth"
  | "tls"
  | "tunnel"
  | "query"
  | "cancelled"
  | "readOnly"
  | "input"
  | "io"
  | "vault"
  | "network"
  | "stale"
  | "internal";

export interface AppError {
  kind: ErrorKind;
  message: string;
  hint?: string;
  detail?: string;
  position?: number;
}
export type TlsMode = "disable" | "prefer" | "require" | "verify";
export type SshAuth = "password" | "key" | "agent";
export interface Target {
  path: string;
  host: string;
  port: number;
  user: string;
  database: string;
  tls: TlsMode;
  caPath: string;
  windowsAuth: boolean;
  ssh: { enabled: boolean; host: string; port: number; user: string; auth: SshAuth; keyPath: string };
}
export type Environment = "development" | "staging" | "production";
export interface Profile {
  id: string;
  name: string;
  engine: Dialect;
  color: string;
  environment: Environment;
  readOnly: boolean;
  target: Target;
  sample: boolean;
}
export interface NewSecrets {
  password?: string;
  sshPassword?: string;
  sshPassphrase?: string;
}
export interface HostKey {
  host: string;
  port: number;
  algorithm: string;
  fingerprint: string;
  previous: string | null;
}
export type Connected = { type: "ready"; server: string } | { type: "hostKey"; key: HostKey };
export interface Bootstrap {
  version: string;
  dataDir: string;
  connections: Profile[];
  ui: string | null;
  workspace: string | null;
  undoDays: number;
}
export interface TableColumn {
  name: string;
  typeName: string;
  nullable: boolean;
  default: string | null;
  pk: number;
  generated: boolean;
  identity: string | null;
}
export interface Table {
  name: string;
  kind: "table" | "view" | "matview";
  rows: string | null;
  columns: TableColumn[];
}
export interface ForeignKey {
  name: string;
  schema: string;
  table: string;
  columns: string[];
  refSchema: string;
  refTable: string;
  refColumns: string[];
}
export interface Catalog {
  defaultSchema: string;
  schemas: { name: string; tables: Table[] }[];
  foreignKeys: ForeignKey[];
}
export interface Detail {
  indexes: { name: string; columns: string[]; unique: boolean; primary: boolean; note: string }[];
  constraints: { name: string; kind: string; definition: string }[];
  ddl: string;
  ddlRebuilt: boolean;
}
export interface Column {
  name: string;
  typeName: string;
  kind: Kind;
}
export type WireCell = null | string | { k: Kind; v: string; n: number };
export type EndState = "complete" | "limited" | "cancelled" | "failed";
export type RunEvent =
  | { type: "resultStart"; resultId: string; statement: number; columns: Column[]; sql: string }
  | { type: "progress"; resultId: string; rows: number }
  | { type: "resultEnd"; resultId: string; rows: number; state: EndState; elapsedMs: number }
  | {
      type: "statement";
      statement: number;
      verb: string;
      affected: number | null;
      elapsedMs: number;
      sql: string;
      /** Set when the change can be taken back. */
      change: number | null;
    };
export interface RunSummary {
  elapsedMs: number;
  statements: number;
  inTransaction: boolean | null;
}
export type Risk = "updateWithoutWhere" | "deleteWithoutWhere" | "truncate" | "drop";
export interface Warning {
  risk: Risk | null;
  verb: string;
  sql: string;
}
type Text = string | null;
/** The changed rows of one table. */
export interface Sheet {
  table: string;
  key: string[];
  columns: string[];
  moreColumns: number;
  updated: number;
  inserted: number;
  deleted: number;
  rows: {
    kind: "update" | "insert" | "delete";
    key: string[];
    /** Old and new value for each column, or null where nothing changed. */
    cells: ([Text, Text] | null)[];
  }[];
  /** What each column went from and to, counted over every row. */
  moves: { column: string; top: [Text, Text, number][]; other: number }[];
}
/** What a statement did when it was tried and rolled back. */
export interface Preview {
  id: string;
  /** Why the rows cannot be shown, when they cannot. */
  blind: string | null;
  delete: boolean;
  table: string;
  total: number;
  same: number;
  sheets: Sheet[];
  changed: number;
  linked: { table: string; deleted: number; cleared: number }[];
  triggers: boolean;
  lasting: string | null;
}
export interface SavedChange {
  id: number;
  connectionId: string;
  connectionName: string;
  schema: string;
  table: string;
  verb: "UPDATE" | "DELETE" | "EDIT" | "UNDO";
  sql: string;
  ranAt: number;
  rows: number;
  /** Rows in other tables that changed with them. */
  linked: number;
  undoneAt: number | null;
}
export interface UndoPreview {
  id: string;
  sql: string[];
  sheets: Sheet[];
  changed: number;
  skipped: number;
}
export type Op =
  | "eq"
  | "ne"
  | "gt"
  | "gte"
  | "lt"
  | "lte"
  | "contains"
  | "notContains"
  | "startsWith"
  | "endsWith"
  | "isNull"
  | "notNull"
  | "isEmpty";
export interface Browse {
  schema: string;
  table: string;
  filters: { column: string; kind: Kind; op: Op; value: string }[];
  sort: [string, boolean] | null;
}
export interface Browsed {
  sql: string;
  elapsedMs: number;
  key: string[];
  locked: string | null;
}
export interface FullCell {
  kind: Kind;
  text: string;
  bytes: number;
  complete: boolean;
}
export type NewValue = { type: "null" } | { type: "default" } | { type: "text"; text: string };
export interface Assign {
  column: number;
  value: NewValue;
}
export type Edit =
  | { type: "update"; row: number; values: Assign[] }
  | { type: "insert"; values: Assign[] }
  | { type: "delete"; row: number };
export type Format = "csv" | "tsv" | "json" | "sql" | "markdown";
export interface PlanNode {
  kind: string;
  target: string | null;
  totalCost: number;
  selfCost: number;
  planRows: number;
  actualRows: number | null;
  loops: number | null;
  totalMs: number | null;
  selfMs: number | null;
  share: number;
  misestimate: number | null;
  neverRan: boolean;
  details: [string, string][];
  children: PlanNode[];
}
export interface Plan {
  root: PlanNode;
  analyzed: boolean;
  planningMs: number | null;
  executionMs: number | null;
}
export interface HistoryItem {
  id: number;
  connectionId: string | null;
  connectionName: string;
  sql: string;
  ranAt: number;
  durationMs: number;
  rows: number | null;
  error: string | null;
}
export interface Saved {
  id: string;
  name: string;
  body: string;
  kind: "query" | "snippet";
  trigger: string;
  updatedAt: number;
}
export interface ExportOptions {
  format: Format;
  header: boolean;
  ddl: boolean;
}
export interface Done {
  rows: number;
  bytes: number | null;
  elapsedMs: number;
}
export interface CsvOptions {
  delimiter: string;
  header: boolean;
  emptyIsNull: boolean;
}
export interface ImportPreview {
  delimiter: string;
  names: string[];
  rows: (string | null)[][];
  kinds: Kind[];
  types: string[];
}
export interface ImportPlan {
  source: "csv" | "json";
  csv: CsvOptions;
  schema: string;
  table: string;
  create: boolean;
  mapping: { source: number; column: string; typeName: string }[];
}
export interface AiSettings {
  provider: "anthropic" | "compatible";
  model: string;
  baseUrl: string;
}
export interface AiStatus {
  settings: AiSettings;
  hasKey: boolean;
  destination: string;
}
export type TableRef = [schema: string, table: string];

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}
export function toError(e: unknown): AppError {
  if (isAppError(e)) return e;
  return {
    kind: "internal",
    message: "Querywell hit an unexpected problem.",
    hint: "Try again. If it keeps happening, restart Querywell.",
    detail: String(e),
  };
}

function channel<T>(on: (v: T) => void) {
  const c = new Channel<T>();
  c.onmessage = on;
  return c;
}

export const ipc = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  setSetting: (key: "ui" | "workspace", value: string) => invoke<void>("set_setting", { key, value }),
  openLink: (name: "author" | "source") => invoke<void>("open_link", { name }),
  openNotices: () => invoke<void>("open_notices"),
  openDataFolder: () => invoke<void>("open_data_folder"),

  connections: () => invoke<Profile[]>("connections"),
  saveConnection: (profile: Profile, secrets: NewSecrets) =>
    invoke<Profile>("save_connection", { profile, secrets }),
  deleteConnection: (id: string) => invoke<void>("delete_connection", { id }),
  testConnection: (profile: Profile, secrets: NewSecrets) =>
    invoke<Connected>("test_connection", { profile, secrets }),
  connect: (id: string) => invoke<Connected>("connect", { id }),
  disconnect: (id: string) => invoke<void>("disconnect", { id }),
  trustHost: (k: HostKey) =>
    invoke<void>("trust_host", {
      host: k.host,
      port: k.port,
      algorithm: k.algorithm,
      fingerprint: k.fingerprint,
    }),
  createSample: () => invoke<Profile>("create_sample"),
  catalog: (connection: string, refresh = false) => invoke<Catalog>("catalog", { connection, refresh }),
  tableDetail: (connection: string, schema: string, table: string) =>
    invoke<Detail>("table_detail", { connection, schema, table }),

  statementAt: (text: string, cursor: number, dialect: Dialect) =>
    invoke<[number, number] | null>("statement_at", { text, cursor, dialect }),
  warnings: (connection: string, text: string) => invoke<Warning[]>("warnings", { connection, text }),
  run: (
    connection: string,
    tab: string,
    text: string,
    options: { confirmed: boolean; offset: number; rowLimit: number; preview?: string },
    on: (e: RunEvent) => void,
  ) => invoke<RunSummary>("run_sql", { connection, tab, text, options, events: channel(on) }),
  cancelRun: (tab: string) => invoke<void>("cancel_run", { tab }),
  closeTab: (tab: string) => invoke<void>("close_tab", { tab }),
  browse: (connection: string, tab: string, query: Browse, limit: number, on: (e: RunEvent) => void) =>
    invoke<Browsed>("browse", { connection, tab, query, limit, events: channel(on) }),
  rows: (result: string, start: number, count: number) =>
    invoke<WireCell[][]>("rows", { result, start, count }),
  cell: (result: string, row: number, column: number) => invoke<FullCell>("cell", { result, row, column }),
  setView: (
    result: string,
    filters: { column: number; op: Op; value: string }[],
    sort: { column: number; descending: boolean } | null,
  ) => invoke<number>("set_view", { result, filters, sort }),
  formatRows: (
    result: string,
    ranges: [number, number][],
    columns: number[],
    format: Format,
    header: boolean,
  ) => invoke<string>("format_rows", { result, ranges, columns, format, header }),
  previewChanges: (result: string, edits: Edit[]) =>
    invoke<[plan: string, statements: string[]]>("preview_changes", { result, edits }),
  applyChanges: (result: string, plan: string) =>
    invoke<{ saved: number; change: number | null }>("apply_changes", { result, plan }),
  previewRun: (connection: string, tab: string, text: string) =>
    invoke<Preview | null>("preview_run", { connection, tab, text }),
  changes: () => invoke<SavedChange[]>("changes"),
  forgetChanges: (id: number | null) => invoke<void>("forget_changes", { id }),
  undoPreview: (id: number) => invoke<UndoPreview>("undo_preview", { id }),
  saveUndo: (plan: string, path: string) => invoke<void>("save_undo", { plan, path }),
  undoApply: (plan: string) => invoke<{ rows: number; differs: string[] }>("undo_apply", { plan }),
  setZoom: (percent: number) => invoke<void>("set_zoom", { percent }),
  setUndoDays: (days: number) => invoke<void>("set_undo_days", { days }),
  explain: (connection: string, text: string, analyze: boolean) =>
    invoke<Plan>("explain", { connection, text, analyze }),

  history: (search: string, before: number | null) => invoke<HistoryItem[]>("history", { search, before }),
  clearHistory: (id: number | null) => invoke<void>("clear_history", { id }),
  saved: () => invoke<Saved[]>("saved"),
  putSaved: (item: Saved) => invoke<Saved>("put_saved", { item }),
  deleteSaved: (id: string) => invoke<void>("delete_saved", { id }),

  pickOpen: (kind: string) => invoke<string | null>("pick_open", { kind }),
  pickSave: (kind: string, name: string) => invoke<string | null>("pick_save", { kind, name }),
  exportResult: (
    job: string,
    result: string,
    path: string,
    options: ExportOptions,
    on: (n: number) => void,
  ) => invoke<Done>("export_result", { job, result, path, options, events: channel(on) }),
  exportTables: (
    job: string,
    connection: string,
    tables: TableRef[],
    path: string,
    options: ExportOptions,
    on: (n: number) => void,
  ) => invoke<Done>("export_tables", { job, connection, tables, path, options, events: channel(on) }),
  importPreview: (connection: string, path: string, source: "csv" | "json", csv: CsvOptions | null) =>
    invoke<{ preview: ImportPreview; csv: CsvOptions }>("import_preview", { connection, path, source, csv }),
  importRows: (job: string, connection: string, path: string, plan: ImportPlan, on: (n: number) => void) =>
    invoke<Done>("import_rows", { job, connection, path, plan, events: channel(on) }),
  importSql: (job: string, connection: string, path: string, confirmed: boolean, on: (n: number) => void) =>
    invoke<Done>("import_sql", { job, connection, path, confirmed, events: channel(on) }),
  cancelJob: (job: string) => invoke<void>("cancel_job", { job }),
  exportUserData: (path: string) => invoke<void>("export_user_data", { path }),

  aiStatus: () => invoke<AiStatus>("ai_status"),
  setAi: (settings: AiSettings, key: string | null) => invoke<AiStatus>("set_ai", { settings, key }),
  aiPreview: (connection: string, tables: TableRef[]) => invoke<string>("ai_preview", { connection, tables }),
  aiGenerate: (connection: string, question: string, tables: TableRef[]) =>
    invoke<string>("ai_generate", { connection, question, tables }),
};
