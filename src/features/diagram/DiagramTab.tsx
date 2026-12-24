// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconKey, IconMaximize, IconMinus, IconPlus } from "@tabler/icons-react";
import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cx, ErrorNotice, IconButton, Spinner } from "@/components/ui";
import { openTable } from "@/lib/actions";
import { plural } from "@/lib/format";
import { toError } from "@/lib/ipc";
import { useCatalog } from "@/lib/queries";
import { patchTab, type Tab } from "@/lib/store";
import { arrange, HEADER, LINE, MAX_TABLES } from "./layout";

export function DiagramTab({ tab }: { tab: Tab }) {
  const { data, error } = useCatalog(tab.connection);
  const [filter, setFilter] = useState("");
  const term = useDeferredValue(filter);
  const [keysOnly, setKeysOnly] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const schemas = data?.schemas.filter((s) => s.tables.some((t) => t.kind === "table")) ?? [];
  const schema =
    tab.schema ??
    (schemas.length > 1
      ? (schemas.find((s) => s.name === data?.defaultSchema) ?? schemas[0])?.name
      : undefined);
  const d = useMemo(
    () => (data ? arrange(data, { schema: schema || undefined, filter: term, keysOnly }) : null),
    [data, schema, term, keysOnly],
  );

  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ x: 0, y: 0, k: 1 });
  const fitView = useCallback(
    (all = false) => {
      const el = box.current;
      if (!el || !d?.boxes.length) return;
      const k = Math.min(1, el.clientWidth / d.width, el.clientHeight / d.height);
      // Opens large enough to read. The button shows everything.
      const scale = Math.max(all ? 0.05 : 0.55, k);
      setAt({
        k: scale,
        x: Math.max(0, (el.clientWidth - d.width * scale) / 2),
        y: Math.max(0, (el.clientHeight - d.height * scale) / 2),
      });
    },
    [d],
  );
  useLayoutEffect(() => fitView(), [fitView]);
  // Follows the window until the reader has moved or zoomed.
  const moved = useRef(false);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const watch = new ResizeObserver(() => {
      if (!moved.current) fitView();
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, [fitView]);
  const zoom = (by: number, cx?: number, cy?: number) => {
    moved.current = true;
    setAt((a) => {
      const el = box.current;
      const [px, py] = [cx ?? (el?.clientWidth ?? 0) / 2, cy ?? (el?.clientHeight ?? 0) / 2];
      const k = Math.min(2, Math.max(0.05, a.k * by));
      return { k, x: px - ((px - a.x) * k) / a.k, y: py - ((py - a.y) * k) / a.k };
    });
  };
  // React's wheel listener is passive, so this one is added by hand to stop page zoom.
  const zoomRef = useRef(zoom);
  zoomRef.current = zoom;
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const on = (e: WheelEvent) => {
      e.preventDefault();
      moved.current = true;
      if (e.ctrlKey) {
        const r = el.getBoundingClientRect();
        zoomRef.current(Math.exp(-e.deltaY / 300), e.clientX - r.left, e.clientY - r.top);
      } else
        setAt((a) => ({
          ...a,
          x: a.x - (e.shiftKey ? e.deltaY : e.deltaX),
          y: a.y - (e.shiftKey ? 0 : e.deltaY),
        }));
    };
    el.addEventListener("wheel", on, { passive: false });
    return () => el.removeEventListener("wheel", on);
  }, []);
  const drag = (e: React.PointerEvent) => {
    if ((e.target as HTMLElement).closest("[data-box]")) return;
    setPicked(null);
    moved.current = true;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const go = (m: Event) => {
      const p = m as PointerEvent;
      setAt((a) => ({
        ...a,
        x: a.x + p.movementX / devicePixelRatio,
        y: a.y + p.movementY / devicePixelRatio,
      }));
    };
    el.addEventListener("pointermove", go);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", go), {
      once: true,
    });
  };
  const near = useMemo(() => {
    if (!picked || !d) return null;
    const s = new Set([picked]);
    for (const l of d.links) {
      if (l.from === picked) s.add(l.to);
      if (l.to === picked) s.add(l.from);
    }
    return s;
  }, [picked, d]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        role="toolbar"
        aria-label="Diagram"
        className="flex h-9 shrink-0 items-center gap-2 border-b px-1.5"
      >
        {schemas.length > 1 && (
          <select
            aria-label="Schema"
            className="field"
            style={{ width: 150 }}
            value={schema}
            onChange={(e) => patchTab(tab.id, { schema: e.target.value })}
          >
            {schemas.map((s) => (
              <option key={s.name}>{s.name}</option>
            ))}
          </select>
        )}
        <input
          aria-label="Filter tables"
          placeholder="Filter tables"
          className="field"
          style={{ width: 200 }}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
        <label className="flex shrink-0 items-center gap-1.5 whitespace-nowrap text-muted">
          <input
            type="checkbox"
            className="accent-[var(--ink)]"
            checked={keysOnly}
            onChange={(e) => setKeysOnly(e.target.checked)}
          />
          Keys only
        </label>
        <span className="flex-1" />
        {d && (
          <span className="min-w-0 truncate text-12 text-muted">
            {d.total > MAX_TABLES
              ? `${MAX_TABLES} of ${plural(d.total, "table")} shown. Filter for others.`
              : plural(d.total, "table")}
          </span>
        )}
        <IconButton label="Zoom out" onClick={() => zoom(0.8)}>
          <IconMinus size={15} />
        </IconButton>
        <span className="w-9 text-center font-mono text-12 text-muted">{Math.round(at.k * 100)}%</span>
        <IconButton label="Zoom in" onClick={() => zoom(1.25)}>
          <IconPlus size={15} />
        </IconButton>
        <IconButton
          label="Fit to window"
          onClick={() => {
            moved.current = true;
            fitView(true);
          }}
        >
          <IconMaximize size={15} />
        </IconButton>
      </div>
      <div
        ref={box}
        className="relative min-h-0 flex-1 touch-none overflow-hidden bg-sheet"
        onPointerDown={drag}
      >
        {error ? (
          <div className="p-3">
            <ErrorNotice error={toError(error)} />
          </div>
        ) : !d ? (
          <p className="flex items-center gap-2 p-3 text-muted">
            <Spinner /> Reading the schema
          </p>
        ) : !d.boxes.length ? (
          <div className="grid h-full place-items-center text-muted">
            {filter ? "No table matches." : "There are no tables to draw yet."}
          </div>
        ) : (
          <div
            className="absolute top-0 left-0 origin-top-left"
            style={{ transform: `translate(${at.x}px, ${at.y}px) scale(${at.k})` }}
          >
            <svg width={d.width} height={d.height} className="absolute overflow-visible" aria-hidden="true">
              <defs>
                <marker
                  id="one"
                  viewBox="0 0 8 8"
                  refX="7"
                  refY="4"
                  markerWidth="8"
                  markerHeight="8"
                  orient="auto"
                >
                  <path d="M4 0v8" stroke="context-stroke" fill="none" />
                </marker>
                <marker
                  id="many"
                  viewBox="0 0 10 10"
                  refX="1"
                  refY="5"
                  markerWidth="10"
                  markerHeight="10"
                  orient="auto"
                >
                  <path d="M1 0L9 5L1 10" stroke="context-stroke" fill="none" />
                </marker>
              </defs>
              {d.links.map((l) => {
                const on = picked !== null && (l.from === picked || l.to === picked);
                return (
                  <path
                    key={l.id}
                    d={l.path}
                    fill="none"
                    stroke={on ? "var(--focus)" : "var(--line-strong)"}
                    strokeWidth={on ? 2 : 1}
                    opacity={picked && !on ? 0.35 : 1}
                    markerStart="url(#many)"
                    markerEnd="url(#one)"
                  />
                );
              })}
            </svg>
            {d.boxes.map((b) => (
              <button
                key={b.id}
                type="button"
                data-box
                className={cx(
                  "absolute border border-strong bg-surface text-left",
                  picked === b.id && "border-[var(--focus)]!",
                  near && !near.has(b.id) && "apart",
                )}
                style={{ left: b.x, top: b.y, width: b.w, height: b.h }}
                onClick={() => setPicked(b.id)}
                onDoubleClick={() => openTable(tab.connection, b.schema, b.table.name)}
                onKeyDown={(e) =>
                  e.key === "Enter" && picked === b.id && openTable(tab.connection, b.schema, b.table.name)
                }
              >
                <span
                  className="flex items-center border-b border-strong bg-hover px-2 font-semibold"
                  style={{ height: HEADER - 1 }}
                >
                  <span className="truncate">{b.table.name}</span>
                </span>
                {b.columns.map((c) => (
                  <span
                    key={c.name}
                    className="flex items-center gap-1.5 px-2 font-mono text-11"
                    style={{ height: LINE }}
                  >
                    <span className="w-3 shrink-0">
                      {c.pk > 0 && <IconKey size={11} className="text-muted" />}
                    </span>
                    <span className="truncate">{c.name}</span>
                    <span className="ml-auto max-w-[45%] shrink-0 truncate text-faint">{c.typeName}</span>
                  </span>
                ))}
                {b.more > 0 && (
                  <span className="block px-2 pl-6.5 text-11 text-faint" style={{ height: LINE }}>
                    and {b.more} more
                  </span>
                )}
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
