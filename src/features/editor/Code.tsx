// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { EditorView } from "@codemirror/view";
import { useEffect, useRef } from "react";
import type { Dialect } from "@/lib/ipc";
import { readOnlyState } from "./setup";

export function Code({ text, dialect }: { text: string; dialect: Dialect }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!box.current) return;
    const v = new EditorView({ parent: box.current, state: readOnlyState(text, dialect) });
    return () => v.destroy();
  }, [text, dialect]);
  return <div ref={box} className="h-full min-h-0" />;
}
