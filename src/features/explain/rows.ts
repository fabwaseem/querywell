// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { PlanNode } from "@/lib/ipc";

interface Row {
  id: number;
  node: PlanNode;
  depth: number;
  /** For each level, whether the branch line carries on below this row. */
  rails: boolean[];
  last: boolean;
}

export function rowsOf(root: PlanNode): Row[] {
  const out: Row[] = [];
  const walk = (node: PlanNode, depth: number, rails: boolean[], last: boolean) => {
    out.push({ id: out.length, node, depth, rails, last });
    for (const c of node.children) walk(c, depth + 1, [...rails, !last], c === node.children.at(-1));
  };
  walk(root, 0, [], true);
  return out;
}
