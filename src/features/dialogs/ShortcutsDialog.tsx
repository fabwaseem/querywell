// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { Dialog } from "@/components/ui";
import { keys as shortcut } from "@/lib/system";
import { sheet } from "../shell/shortcuts";

export function ShortcutsDialog() {
  return (
    <Dialog title="Keyboard shortcuts" width={980}>
      <div className="grid grid-cols-3 gap-8">
        {sheet.map(([title, keys]) => (
          <section key={title}>
            <h2 className="mb-2">{title}</h2>
            <dl>
              {keys
                .filter(([, k]) => shortcut(k))
                .map(([label, k]) => (
                  <div key={label} className="flex min-h-7 items-center justify-between gap-3 border-b py-1">
                    <dt className="text-muted">{label}</dt>
                    <dd className="shrink-0 font-mono text-11">{shortcut(k)}</dd>
                  </div>
                ))}
            </dl>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
