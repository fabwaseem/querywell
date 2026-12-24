// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useEffect, useState } from "react";
import { Button } from "@/components/ui";
import { dialectOf } from "@/lib/actions";
import type { AppError } from "@/lib/ipc";
import { useCatalog } from "@/lib/queries";
import { ident } from "./complete";
import { nearest } from "./fix";
import { currentView } from "./registry";
import { errorRange } from "./setup";

/** Next steps for an error the server placed in the text: go there, or take the likely name. */
export function ErrorFix({ error, connection }: { error: AppError; connection: string }) {
  const { data: catalog } = useCatalog(connection);
  const [spot, setSpot] = useState<{ from: number; to: number; word: string; line: number } | null>(null);
  useEffect(() => {
    const doc = currentView()?.state.doc;
    if (!doc || error.position === undefined) return setSpot(null);
    const r = errorRange(doc.toString(), error.position);
    // For a dotted name the wrong part is the last one.
    const whole = doc.sliceString(r.from, r.to);
    const word = whole.split(".").at(-1) ?? whole;
    setSpot({ from: r.to - word.length, to: r.to, word, line: doc.lineAt(r.from).number });
  }, [error]);
  if (!spot) return null;
  const names = new Set(
    catalog?.schemas.flatMap((s) => s.tables.flatMap((t) => [t.name, ...t.columns.map((c) => c.name)])),
  );
  const isName = /^["`[]?[\p{L}_][\p{L}\p{N}_$]*["`\]]?$/u.test(spot.word);
  const guesses = isName && !names.has(spot.word) ? nearest(spot.word.replace(/["`[\]]/g, ""), names) : [];
  const go = (text?: string) => {
    const view = currentView();
    if (!view) return;
    const still = view.state.sliceDoc(spot.from, spot.to) === spot.word;
    if (text && still) view.dispatch({ changes: { from: spot.from, to: spot.to, insert: text } });
    const end = Math.min(view.state.doc.length, text && still ? spot.from + text.length : spot.to);
    // A cursor, not a selection: Ctrl+Enter runs only what is selected.
    view.dispatch({ selection: { anchor: end }, scrollIntoView: true });
    view.focus();
  };
  return (
    <>
      {guesses.map((n) => (
        <Button key={n} onClick={() => go(ident(n, dialectOf(connection)))}>
          Change to {n}
        </Button>
      ))}
      <Button onClick={() => go()}>Go to line {spot.line}</Button>
    </>
  );
}
