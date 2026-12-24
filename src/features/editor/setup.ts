// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  acceptCompletion,
  autocompletion,
  type CompletionSource,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  snippetCompletion,
} from "@codemirror/autocomplete";
import {
  addCursorAbove,
  addCursorBelow,
  defaultKeymap,
  history,
  historyKeymap,
  indentLess,
  indentMore,
} from "@codemirror/commands";
import {
  keywordCompletionSource,
  MSSQL,
  MySQL,
  PostgreSQL,
  type SQLDialect,
  SQLite,
  sql,
} from "@codemirror/lang-sql";
import {
  bracketMatching,
  HighlightStyle,
  indentOnInput,
  indentUnit,
  syntaxHighlighting,
} from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import {
  Compartment,
  EditorState,
  type Extension,
  type StateCommand,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  crosshairCursor,
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
  placeholder,
  rectangularSelection,
} from "@codemirror/view";
import { tags as t } from "@lezer/highlight";
import type { Catalog, Dialect, Saved } from "@/lib/ipc";
import { keys } from "@/lib/system";
import { schemaSource } from "./complete";

const dialects: Record<Dialect, SQLDialect> = {
  sqlite: SQLite,
  postgres: PostgreSQL,
  mysql: MySQL,
  mssql: MSSQL,
};

/** Almost no colour: structure comes from weight, values from the grid's type hints. */
const highlight = HighlightStyle.define([
  { tag: t.keyword, color: "var(--sql-keyword)", fontWeight: "600" },
  { tag: t.string, color: "var(--sql-string)" },
  // Quoted names are names, not text.
  { tag: t.special(t.string), color: "var(--ink)" },
  { tag: [t.number, t.bool, t.null], color: "var(--type-number)" },
  { tag: t.typeName, color: "var(--type-date)" },
  { tag: [t.lineComment, t.blockComment], color: "var(--sql-comment)", fontStyle: "italic" },
  { tag: [t.operator, t.punctuation], color: "var(--muted)" },
]);

export const setError = StateEffect.define<{ from: number; to: number } | null>();
const errorMark = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    let next = tr.docChanged ? Decoration.none : marks;
    for (const e of tr.effects) {
      if (e.is(setError))
        next = e.value
          ? Decoration.set([Decoration.mark({ class: "cm-sql-error" }).range(e.value.from, e.value.to)])
          : Decoration.none;
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** The word at a server-reported position, so there is always something to underline. */
export function errorRange(doc: string, at: number) {
  const from = Math.min(at, Math.max(0, doc.length - 1));
  const word = /^["`[]?[\w$.]+["`\]]?|^\S/.exec(doc.slice(from, from + 200))?.[0];
  return { from, to: Math.min(doc.length, from + (word?.length ?? 1)) };
}

const language = new Compartment();
const snippets = new Compartment();

const languageFor = (d: Dialect, c: Catalog | undefined, upper: boolean) => [
  dialects[d].extension,
  dialects[d].language.data.of({
    autocomplete: schemaSource(c, d, upper, keywordCompletionSource(dialects[d], upper)),
  }),
];

function snippetSource(saved: Saved[]): CompletionSource {
  const list = saved.filter((s) => s.kind === "snippet" && s.trigger);
  const make = (boost: number) =>
    list.map((s) => snippetCompletion(s.body, { label: s.trigger, detail: s.name, type: "text", boost }));
  // Whole statements lead where a statement starts. Elsewhere real names go first.
  const [first, last] = [make(40), make(-30)];
  return (ctx) => {
    const word = ctx.matchBefore(/\w+/);
    const from = word?.from ?? ctx.pos;
    const before = ctx.state.sliceDoc(Math.max(0, from - 2000), from);
    const start = /(?:^|;)\s*$/.test(before);
    if (before.endsWith(".") || !(word || (ctx.explicit && start))) return null;
    return { from, options: start ? first : last, validFor: /^\w*$/ };
  };
}
const snippetData = (saved: Saved[]) => {
  // One source for its lifetime: the editor drops answers from a source it has not seen before.
  const data = [{ autocomplete: snippetSource(saved) }];
  return EditorState.languageData.of(() => data);
};

/** Tab indents selected lines, and otherwise adds spaces where the cursor is. */
const tab: StateCommand = ({ state, dispatch }) => {
  if (state.selection.ranges.some((r) => !r.empty)) return indentMore({ state, dispatch });
  dispatch(state.update(state.replaceSelection("  "), { scrollIntoView: true, userEvent: "input" }));
  return true;
};

export interface Setup {
  text: string;
  dialect: Dialect;
  catalog: Catalog | undefined;
  saved: Saved[];
  upper: boolean;
  keys: Parameters<typeof keymap.of>[0];
}

export function createState(o: Setup): EditorState {
  const extensions: Extension[] = [
    keymap.of(o.keys),
    lineNumbers(),
    highlightActiveLine(),
    highlightActiveLineGutter(),
    history(),
    drawSelection(),
    rectangularSelection(),
    crosshairCursor(),
    EditorState.allowMultipleSelections.of(true),
    EditorView.clickAddsSelectionRange.of((e) => e.altKey),
    indentOnInput(),
    indentUnit.of("  "),
    bracketMatching(),
    closeBrackets(),
    autocompletion({ maxRenderedOptions: 60, activateOnTypingDelay: 40, interactionDelay: 20 }),
    highlightSelectionMatches(),
    search({ top: true }),
    errorMark,
    syntaxHighlighting(highlight),
    language.of(languageFor(o.dialect, o.catalog, o.upper)),
    snippets.of(snippetData(o.saved)),
    placeholder(`Write SQL, then press ${keys("Ctrl+Enter")}`),
    EditorView.contentAttributes.of({ tabindex: "0", "aria-label": "SQL editor" }),
    keymap.of([
      { key: "Ctrl-Alt-ArrowUp", run: addCursorAbove },
      { key: "Ctrl-Alt-ArrowDown", run: addCursorBelow },
      { key: "Tab", run: acceptCompletion },
      ...closeBracketsKeymap,
      ...completionKeymap,
      ...searchKeymap,
      ...historyKeymap,
      { key: "Tab", run: tab, shift: indentLess },
      ...defaultKeymap,
    ]),
  ];
  return EditorState.create({ doc: o.text, extensions });
}

export const updateLanguage = (d: Dialect, c: Catalog | undefined, upper: boolean) =>
  language.reconfigure(languageFor(d, c, upper));
export const updateSnippets = (saved: Saved[]) => snippets.reconfigure(snippetData(saved));

/** A small read-only view for SQL shown in dialogs and the structure page. */
export function readOnlyState(text: string, dialect: Dialect) {
  return EditorState.create({
    doc: text,
    extensions: [
      EditorState.readOnly.of(true),
      EditorView.editable.of(false),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ tabindex: "0", "aria-label": "SQL" }),
      syntaxHighlighting(highlight),
      sql({ dialect: dialects[dialect] }),
    ],
  });
}
