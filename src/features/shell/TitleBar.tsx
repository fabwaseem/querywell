// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconSearch } from "@tabler/icons-react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { cx } from "@/components/ui";
import { engineName } from "@/lib/format";
import { show, useFront, useProfile, useStore } from "@/lib/store";
import { isMac, keys } from "@/lib/system";

/** The maximise button is covered by a small system window, which reports its state here. */
function useMaximize() {
  const [maximized, setMaximized] = useState(false);
  const [state, setState] = useState("idle");
  useEffect(() => {
    const w = getCurrentWindow();
    const read = () => void w.isMaximized().then(setMaximized);
    read();
    const stops = [w.onResized(read), listen<string>("maximize-button", (e) => setState(e.payload))];
    return () => {
      for (const s of stops) void s.then((f) => f());
    };
  }, []);
  return { maximized, state };
}

const button =
  "grid h-9 w-[46px] shrink-0 place-items-center text-muted hover:bg-hover hover:text-ink active:bg-line";

export function TitleBar() {
  const profile = useProfile(useStore((s) => s.active));
  const tab = useFront();
  return (
    <header
      data-tauri-drag-region
      className={cx("flex h-9 shrink-0 items-center bg-ground", isMac ? "pr-3 pl-20" : "pl-3")}
    >
      <div data-tauri-drag-region className="flex min-w-0 flex-1 items-baseline gap-2 truncate">
        {profile ? (
          <>
            <span data-tauri-drag-region className="truncate font-semibold">
              {profile.name}
            </span>
            <span
              data-tauri-drag-region
              className="hidden shrink-[9] truncate text-12 text-muted min-[1200px]:block"
            >
              {tab ? tab.title : engineName[profile.engine]}
            </span>
          </>
        ) : (
          <span data-tauri-drag-region className="font-semibold">
            Querywell
          </span>
        )}
      </div>
      <button
        type="button"
        className="flex h-6 w-[320px] shrink items-center gap-2 border border-line bg-surface px-2 text-12 text-faint hover:border-strong hover:text-muted"
        onClick={() => show({ type: "palette" })}
      >
        <IconSearch size={13} />
        <span className="truncate">Find a table or command</span>
        <span className="kbd">{keys("Ctrl+K")}</span>
      </button>
      <div data-tauri-drag-region className="h-full flex-1" />
      {!isMac && <WindowButtons />}
    </header>
  );
}

/** macOS puts its own buttons over the left end of the bar instead. */
function WindowButtons() {
  const w = getCurrentWindow();
  const { maximized, state } = useMaximize();
  return (
    <>
      <button type="button" aria-label="Minimize" className={button} onClick={() => void w.minimize()}>
        <svg width="10" height="10" aria-hidden="true">
          <path d="M0 5.5h10" stroke="currentColor" />
        </svg>
      </button>
      <button
        type="button"
        aria-label={maximized ? "Restore" : "Maximize"}
        className={cx(
          button,
          state === "hover" && "bg-hover text-ink",
          state === "pressed" && "bg-line text-ink",
        )}
        onClick={() => void w.toggleMaximize()}
      >
        <svg width="10" height="10" fill="none" stroke="currentColor" aria-hidden="true">
          {maximized ? <path d="M2.5 2.5v-2h7v7h-2M.5 2.5h7v7h-7z" /> : <path d="M.5.5h9v9h-9z" />}
        </svg>
      </button>
      <button
        type="button"
        aria-label="Close"
        className={cx(button, "hover:bg-[#c42b1c] hover:text-white active:bg-[#a52418]")}
        onClick={() => void w.close()}
      >
        <svg width="10" height="10" stroke="currentColor" aria-hidden="true">
          <path d="M0 0l10 10M10 0L0 10" />
        </svg>
      </button>
    </>
  );
}
