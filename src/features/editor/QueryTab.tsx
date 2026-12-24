// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { EditorView } from "@codemirror/view";
import {
  IconBolt,
  IconDeviceFloppy,
  IconPlayerPlayFilled,
  IconPlayerStopFilled,
  IconRoute,
  IconSparkles,
  IconTextWrap,
} from "@tabler/icons-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, DropMenu, IconButton, Splitter } from "@/components/ui";
import { cancelRun, explainSql, report, runSql } from "@/lib/actions";
import { ipc } from "@/lib/ipc";
import { useCatalog, useSaved } from "@/lib/queries";
import {
  get,
  patchTab,
  profileOf,
  runOf,
  setPrefs,
  show,
  type Tab,
  toast,
  useRun,
  useStore,
} from "@/lib/store";
import { keys } from "@/lib/system";
import { Results } from "../grid/Results";
import { formatSql } from "./format";
import { saveTab, setView, states } from "./registry";
import { createState, errorRange, setError, updateLanguage, updateSnippets } from "./setup";

interface Handlers {
  start: (all: boolean, rowLimit?: number) => Promise<unknown>;
  explain: (analyze: boolean) => Promise<unknown>;
  format: () => Promise<unknown>;
}
const handlers = new Map<string, Handlers>();

export function QueryTab({ tab }: { tab: Tab }) {
  const host = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const run = useRun(tab.id);
  const split = useStore((s) => s.prefs.split);
  const upper = useStore((s) => s.prefs.keywordCase !== "lower");
  const { data: catalog } = useCatalog(tab.connection);
  const { data: saved } = useSaved();
  const dialect = profileOf(tab.connection)?.engine ?? "sqlite";
  const [selected, setSelected] = useState(false);
  const current = useRef(tab);
  current.current = tab;

  /** The selection, or else the statement around the cursor. */
  const target = useCallback(async () => {
    const v = view.current;
    if (!v) return null;
    const { from, to } = v.state.selection.main;
    const text = v.state.doc.toString();
    if (from !== to) return { text: text.slice(from, to), offset: from };
    try {
      const r = await ipc.statementAt(text, from, dialect);
      return r ? { text: text.slice(r[0], r[1]), offset: r[0] } : null;
    } catch (e) {
      report(e);
      return null;
    }
  }, [dialect]);

  const start = useCallback(
    async (all: boolean, rowLimit?: number) => {
      const v = view.current;
      if (!v || runOf(tab.id).running) return;
      v.dispatch({ effects: setError.of(null) });
      const t = all ? { text: v.state.doc.toString(), offset: 0 } : await target();
      if (!t?.text.trim()) return toast("There is no SQL to run yet.");
      await runSql({ tab: current.current, ...t, rowLimit });
    },
    [tab.id, target],
  );
  const explain = useCallback(
    async (analyze: boolean) => {
      const t = await target();
      if (t) await explainSql(current.current, t.text, analyze);
    },
    [target],
  );
  const format = useCallback(async () => {
    const v = view.current;
    if (!v) return;
    const { from, to } = v.state.selection.main;
    const [a, b] = from === to ? [0, v.state.doc.length] : [from, to];
    try {
      const text = await formatSql(v.state.sliceDoc(a, b), dialect, get().prefs.keywordCase);
      v.dispatch({
        changes: { from: a, to: b, insert: text },
        selection: { anchor: Math.min(from, a + text.length) },
      });
    } catch (e) {
      toast("This SQL could not be formatted.", { tone: "danger", detail: String(e).split("\n")[0] });
    }
  }, [dialect]);

  // Editor states outlive this component, so their keys look the handlers up each time.
  handlers.set(tab.id, { start, explain, format });

  // biome-ignore lint/correctness/useExhaustiveDependencies: the editor lives as long as the tab is in front
  useEffect(() => {
    if (!host.current) return;
    const old = states.get(tab.id);
    let timer = 0;
    const id = tab.id;
    const key = (f: (h: Handlers) => unknown) => () => {
      const h = handlers.get(id);
      if (h) f(h);
      return true;
    };
    const state =
      old?.state ??
      createState({
        text: tab.text ?? "",
        dialect,
        catalog,
        saved: saved ?? [],
        upper,
        keys: [
          { key: "Mod-Enter", run: key((h) => void h.start(false)) },
          { key: "Mod-Shift-Enter", run: key((h) => void h.start(true)) },
          { key: "Mod-Shift-f", run: key((h) => void h.format()) },
          { key: "Mod-e", run: key((h) => dialect === "postgres" && void h.explain(false)) },
          {
            key: "Mod-s",
            run: key(() => {
              const t = get().tabs.find((x) => x.id === id);
              if (t) saveTab(t);
            }),
          },
        ],
      });
    const v = new EditorView({
      parent: host.current,
      state,
      dispatchTransactions: (trs, v) => {
        v.update(trs);
        setSelected(!v.state.selection.main.empty);
        if (trs.some((tr) => tr.docChanged)) {
          clearTimeout(timer);
          timer = window.setTimeout(save, 400);
        }
      },
    });
    const save = () => patchTab(tab.id, { text: v.state.doc.toString() });
    view.current = v;
    setView(v);
    if (old) requestAnimationFrame(() => v.scrollDOM.scrollTo(0, old.scroll));
    v.focus();
    return () => {
      clearTimeout(timer);
      if (get().tabs.some((t) => t.id === tab.id)) {
        states.set(tab.id, { state: v.state, scroll: v.scrollDOM.scrollTop });
        if (v.state.doc.toString() !== current.current.text) save();
      }
      setView(null);
      view.current = null;
      v.destroy();
    };
  }, [tab.id]);

  useEffect(() => {
    view.current?.dispatch({ effects: updateLanguage(dialect, catalog, upper) });
  }, [dialect, catalog, upper]);
  useEffect(() => {
    if (saved) view.current?.dispatch({ effects: updateSnippets(saved) });
  }, [saved]);
  useEffect(() => {
    const v = view.current;
    if (!v || run.error?.position === undefined) return;
    const r = errorRange(v.state.doc.toString(), run.error.position);
    if (r.to > r.from) v.dispatch({ effects: [setError.of(r), EditorView.scrollIntoView(r.from)] });
  }, [run.error]);

  const hasResults =
    run.running ||
    run.results.length > 0 ||
    run.messages.length > 0 ||
    run.error !== null ||
    run.plan !== null;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div role="toolbar" aria-label="Query" className="flex h-9 shrink-0 items-center gap-1 border-b px-1.5">
        {run.running ? (
          <Button variant="danger" title="Esc" disabled={run.stopping} onClick={() => cancelRun(tab.id)}>
            <IconPlayerStopFilled size={13} /> {run.stopping ? "Cancelling" : "Cancel"}
          </Button>
        ) : (
          <Button variant="primary" title={keys("Ctrl+Enter")} onClick={() => void start(false)}>
            <IconPlayerPlayFilled size={13} /> {selected ? "Run selection" : "Run"}
          </Button>
        )}
        <Button
          variant="plain"
          title={keys("Ctrl+Shift+Enter")}
          disabled={run.running}
          onClick={() => void start(true)}
        >
          Run all
        </Button>
        <span className="mx-1 h-4 w-px bg-line" />
        <IconButton label="Format" keys="Ctrl+Shift+F" onClick={() => void format()}>
          <IconTextWrap size={16} />
        </IconButton>
        <IconButton label="Save" keys="Ctrl+S" onClick={() => saveTab(tab)}>
          <IconDeviceFloppy size={16} />
        </IconButton>
        {dialect === "postgres" && (
          <DropMenu
            trigger={
              <Button variant="plain" disabled={run.running}>
                <IconRoute size={15} /> Explain
              </Button>
            }
            items={[
              { label: "Show the plan", keys: "Ctrl+E", onSelect: () => void explain(false) },
              {
                label: "Run it and measure, then roll back",
                icon: <IconBolt size={14} />,
                onSelect: () => void explain(true),
              },
            ]}
          />
        )}
        <Button variant="plain" onClick={() => show({ type: "assistant", tab: tab.id })}>
          <IconSparkles size={15} /> Ask for SQL
        </Button>
        <span className="flex-1" />
        {run.inTransaction && (
          <span className="flex items-center gap-1">
            <span className="mr-1 text-12 font-semibold text-warn">Transaction open</span>
            <Button
              disabled={run.running}
              onClick={() => void runSql({ tab, text: "COMMIT", offset: 0 }, true)}
            >
              Commit
            </Button>
            <Button
              disabled={run.running}
              onClick={() => void runSql({ tab, text: "ROLLBACK", offset: 0 }, true)}
            >
              Roll back
            </Button>
          </span>
        )}
      </div>
      <div ref={area} className="flex min-h-0 flex-1 flex-col">
        <div ref={host} className="min-h-0" style={{ flex: hasResults ? `0 0 ${split * 100}%` : "1 1 0" }} />
        {hasResults && (
          <>
            <Splitter
              axis="y"
              label="Editor height"
              onMove={(d) => {
                const h = area.current?.clientHeight ?? 600;
                setPrefs({ split: Math.min(0.85, Math.max(0.12, get().prefs.split + d / h)) });
              }}
            />
            <Results tab={tab} onLoadAll={() => void start(false, 0)} />
          </>
        )}
      </div>
    </div>
  );
}
