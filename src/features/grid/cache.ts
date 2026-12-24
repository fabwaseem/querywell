// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { WireCell } from "@/lib/ipc";

type Row = WireCell[];
const CHUNK = 200;
const KEEP = 60;

/** Keeps recently seen blocks of rows and fetches missing ones, newest request first. */
export class RowCache {
  private chunks = new Map<number, Row[]>();
  private loading = new Set<number>();
  private wanted: number[] = [];
  private listeners = new Set<() => void>();
  private generation = 0;
  version = 0;

  constructor(
    private fetchRows: (start: number, count: number) => Promise<Row[]>,
    private onError: (e: unknown) => void = () => {},
  ) {}

  subscribe = (f: () => void) => {
    this.listeners.add(f);
    return () => this.listeners.delete(f);
  };
  snapshot = () => this.version;

  row(i: number): Row | undefined {
    return this.chunks.get(Math.floor(i / CHUNK))?.[i % CHUNK];
  }

  /** Forgets everything, for example after a new sort. Old rows stay until new ones arrive. */
  reset() {
    this.generation++;
    this.chunks.clear();
    this.loading.clear();
    this.wanted = [];
    this.changed();
  }

  /** Asks for rows `from..to`, given how many exist now. */
  need(from: number, to: number, total: number) {
    const last = Math.min(to, total - 1);
    this.wanted = [];
    for (let c = Math.floor(Math.max(0, from) / CHUNK); c * CHUNK <= last; c++) {
      const have = this.chunks.get(c)?.length ?? 0;
      const full = Math.min(CHUNK, total - c * CHUNK);
      if (have < full && !this.loading.has(c)) this.wanted.push(c);
    }
    this.pump();
  }

  private pump() {
    while (this.loading.size < 3) {
      const c = this.wanted.shift();
      if (c === undefined) return;
      const g = this.generation;
      this.loading.add(c);
      this.fetchRows(c * CHUNK, CHUNK).then(
        (rows) => {
          if (g !== this.generation) return;
          this.loading.delete(c);
          this.chunks.delete(c);
          this.chunks.set(c, rows);
          for (const old of this.chunks.keys()) {
            if (this.chunks.size <= KEEP) break;
            this.chunks.delete(old);
          }
          this.changed();
          this.pump();
        },
        (e) => {
          if (g !== this.generation) return;
          this.loading.delete(c);
          this.onError(e);
        },
      );
    }
  }

  private changed() {
    this.version++;
    for (const f of this.listeners) f();
  }
}
