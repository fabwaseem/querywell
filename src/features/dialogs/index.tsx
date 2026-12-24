// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { type Dialog, useStore } from "@/lib/store";
import { AssistantDialog } from "./AssistantDialog";
import { ConfirmDialog, ConfirmRunDialog, HostKeyDialog } from "./Confirm";
import { ConnectionDialog } from "./ConnectionDialog";
import { ExportDialog } from "./ExportDialog";
import { ImportDialog } from "./ImportDialog";
import { Palette } from "./Palette";
import { PreviewDialog } from "./PreviewDialog";
import { ReviewDialog } from "./ReviewDialog";
import { SaveDialog } from "./SaveDialog";
import { SettingsDialog } from "./SettingsDialog";
import { ShortcutsDialog } from "./ShortcutsDialog";
import { UndoDialog } from "./UndoDialog";

function render(d: Dialog) {
  switch (d.type) {
    case "connection":
      return <ConnectionDialog {...d} />;
    case "hostKey":
      return <HostKeyDialog {...d} />;
    case "confirmRun":
      return <ConfirmRunDialog {...d} />;
    case "confirm":
      return <ConfirmDialog {...d} />;
    case "previewRun":
      return <PreviewDialog {...d} />;
    case "undo":
      return <UndoDialog {...d} />;
    case "review":
      return <ReviewDialog {...d} />;
    case "export":
      return <ExportDialog {...d} />;
    case "import":
      return <ImportDialog {...d} />;
    case "save":
      return <SaveDialog {...d} />;
    case "assistant":
      return <AssistantDialog {...d} />;
    case "settings":
      return <SettingsDialog {...d} />;
    case "shortcuts":
      return <ShortcutsDialog />;
    case "palette":
      return <Palette />;
  }
}

export function Dialogs() {
  const dialogs = useStore((s) => s.dialogs);
  // biome-ignore lint/suspicious/noArrayIndexKey: a stack, so position is identity
  return dialogs.map((d, i) => <div key={`${i}-${d.type}`}>{render(d)}</div>);
}
