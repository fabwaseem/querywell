// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconAlertTriangle, IconX } from "@tabler/icons-react";
import { dropToast, useStore } from "@/lib/store";

export function Toasts() {
  const toasts = useStore((s) => s.toasts);
  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed right-3 bottom-9 z-[70] flex w-[340px] flex-col gap-2"
    >
      {toasts.map((t) => (
        <div
          key={t.id}
          className="pointer-events-auto flex items-start gap-2 border border-strong bg-raised py-2 pr-1 pl-3 shadow-[var(--shadow)]"
        >
          {t.tone === "danger" && <IconAlertTriangle size={16} className="mt-px shrink-0 text-danger" />}
          <div className="min-w-0 flex-1">
            <div className="break-words">{t.text}</div>
            {t.detail && <div className="mt-0.5 text-12 break-words text-muted">{t.detail}</div>}
          </div>
          {t.action && (
            <button
              type="button"
              className="px-1 font-semibold underline"
              onClick={() => {
                t.action?.go();
                dropToast(t.id);
              }}
            >
              {t.action.label}
            </button>
          )}
          <button
            type="button"
            aria-label="Dismiss"
            className="grid size-5 place-items-center text-faint hover:text-ink"
            onClick={() => dropToast(t.id)}
          >
            <IconX size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
