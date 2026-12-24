// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useState } from "react";
import { type AppError, type Done, ipc, toError } from "@/lib/ipc";

/** Runs one long import or export with progress and cancel. */
export function useJob() {
  const [job, setJob] = useState<{ id: string; rows: number } | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const start = async (go: (id: string, on: (n: number) => void) => Promise<Done>) => {
    const id = crypto.randomUUID();
    setError(null);
    setJob({ id, rows: 0 });
    try {
      return await go(id, (rows) => setJob((j) => j && { ...j, rows }));
    } catch (e) {
      setError(toError(e));
      return null;
    } finally {
      setJob(null);
    }
  };
  return {
    job,
    error,
    setError,
    start,
    cancel: () => job && void ipc.cancelJob(job.id).catch((e) => setError(toError(e))),
  };
}
