// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { ContextMenu as CM } from "@base-ui/react/context-menu";
import { Dialog as D } from "@base-ui/react/dialog";
import { Menu as M } from "@base-ui/react/menu";
import { Tooltip as T } from "@base-ui/react/tooltip";
import { IconAlertTriangle, IconCheck, IconChevronRight, IconLoader2, IconX } from "@tabler/icons-react";
import { type ComponentProps, type ReactElement, type ReactNode, useId, useRef } from "react";
import { copyText } from "@/lib/actions";
import type { AppError } from "@/lib/ipc";
import { dismiss } from "@/lib/store";
import { keys as shortcut } from "@/lib/system";

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(" ");

export function Button({
  variant,
  className,
  ...p
}: ComponentProps<"button"> & { variant?: "primary" | "danger" | "plain" }) {
  return <button type="button" className={cx("btn", variant && `btn-${variant}`, className)} {...p} />;
}

export function Tip({ label, keys, children }: { label: string; keys?: string; children: ReactElement }) {
  return (
    <T.Root>
      <T.Trigger render={children} delay={450} />
      <T.Portal>
        <T.Positioner sideOffset={5} className="z-60">
          <T.Popup className="popup tip">
            {label}
            {keys && shortcut(keys) && <span className="kbd">{shortcut(keys)}</span>}
          </T.Popup>
        </T.Positioner>
      </T.Portal>
    </T.Root>
  );
}

export function IconButton({
  label,
  keys,
  className,
  ...p
}: ComponentProps<"button"> & { label: string; keys?: string }) {
  return (
    <Tip label={label} keys={keys}>
      <button type="button" aria-label={label} className={cx("btn btn-plain btn-icon", className)} {...p} />
    </Tip>
  );
}

export type Item =
  | {
      label: string;
      icon?: ReactNode;
      keys?: string;
      disabled?: boolean;
      danger?: boolean;
      checked?: boolean;
      onSelect: () => void;
    }
  | { label: string; icon?: ReactNode; items: Item[]; disabled?: boolean }
  | null
  | false
  | undefined;

type Parts = typeof M | typeof CM;
function Items({ items, P }: { items: Item[]; P: Parts }) {
  const shown = items.filter((i) => i !== false && i !== undefined);
  return shown.map((i, n) => {
    if (i === null) {
      return n > 0 && n < shown.length - 1 && shown[n - 1] !== null ? (
        // biome-ignore lint/suspicious/noArrayIndexKey: rules have no identity
        <P.Separator key={`rule-${n}`} className="menu-rule" />
      ) : null;
    }
    if (!i) return null;
    if ("items" in i) {
      return (
        <P.SubmenuRoot key={i.label}>
          <P.SubmenuTrigger className="menu-item" disabled={i.disabled}>
            <span className="grid w-4 place-items-center text-muted">{i.icon}</span>
            {i.label}
            <IconChevronRight size={13} className="ml-auto text-faint" />
          </P.SubmenuTrigger>
          <P.Portal>
            <P.Positioner className="z-50" sideOffset={2} alignOffset={-5}>
              <P.Popup className="popup menu">
                <Items items={i.items} P={P} />
              </P.Popup>
            </P.Positioner>
          </P.Portal>
        </P.SubmenuRoot>
      );
    }
    return (
      <P.Item
        key={i.label}
        className={cx("menu-item", i.danger && "text-danger")}
        disabled={i.disabled}
        onClick={i.onSelect}
      >
        <span className="grid w-4 place-items-center text-muted">
          {i.checked ? <IconCheck size={14} /> : i.icon}
        </span>
        {i.label}
        {i.keys && shortcut(i.keys) && <span className="kbd">{shortcut(i.keys)}</span>}
      </P.Item>
    );
  });
}

export function DropMenu({
  trigger,
  items,
  align = "start",
}: {
  trigger: ReactElement;
  items: Item[];
  align?: "start" | "end";
}) {
  return (
    <M.Root>
      <M.Trigger render={trigger} />
      <M.Portal>
        <M.Positioner className="z-50" sideOffset={3} align={align}>
          <M.Popup className="popup menu">
            <Items items={items} P={M} />
          </M.Popup>
        </M.Positioner>
      </M.Portal>
    </M.Root>
  );
}

/** `items` is read when the menu opens, so it can depend on what was clicked. */
export function ContextMenu({
  children,
  items,
  className,
  ...p
}: { children: ReactNode; items: () => Item[] } & Omit<ComponentProps<"div">, "children">) {
  return (
    <CM.Root>
      <CM.Trigger className={className} {...p}>
        {children}
      </CM.Trigger>
      <CM.Portal>
        <CM.Positioner className="z-50">
          <CM.Popup className="popup menu">
            <Late items={items} />
          </CM.Popup>
        </CM.Positioner>
      </CM.Portal>
    </CM.Root>
  );
}
const Late = ({ items }: { items: () => Item[] }) => <Items items={items()} P={CM} />;

export function Dialog({
  title,
  width = 480,
  height,
  children,
  footer,
  onClose = dismiss,
  busy,
  plain,
}: {
  title: string;
  width?: number;
  height?: number;
  children: ReactNode;
  footer?: ReactNode;
  onClose?: () => void;
  /** Keeps the dialog open while work is under way. */
  busy?: boolean;
  plain?: boolean;
}) {
  const popup = useRef<HTMLDivElement>(null);
  return (
    <D.Root open onOpenChange={(o) => !o && !busy && onClose()}>
      <D.Portal>
        <D.Backdrop className="scrim" />
        <D.Popup
          ref={popup}
          className="dialog"
          style={{ width, height }}
          initialFocus={() =>
            popup.current?.querySelector<HTMLElement>("[data-autofocus]:not(:disabled)") ?? true
          }
        >
          {plain ? (
            <D.Title className="sr-only">{title}</D.Title>
          ) : (
            <header className="flex h-11 shrink-0 items-center border-b pr-2 pl-4">
              <D.Title className="text-15">{title}</D.Title>
              <D.Close aria-label="Close" disabled={busy} className="btn btn-plain btn-icon ml-auto">
                <IconX size={16} />
              </D.Close>
            </header>
          )}
          <div className={cx("min-h-0 flex-1", plain ? "flex flex-col" : "overflow-auto p-4")}>
            {children}
          </div>
          {footer && (
            <footer className="flex shrink-0 items-center justify-end gap-2 border-t px-4 py-3">
              {footer}
            </footer>
          )}
        </D.Popup>
      </D.Portal>
    </D.Root>
  );
}

export function Field({
  label,
  hint,
  children,
  className,
}: {
  label: string;
  hint?: ReactNode;
  children: (id: string) => ReactNode;
  className?: string;
}) {
  const id = useId();
  return (
    <div className={cx("flex min-w-0 flex-col gap-1", className)}>
      <label htmlFor={id} className="text-12 text-muted">
        {label}
      </label>
      {children(id)}
      {hint && <div className="text-12 text-faint">{hint}</div>}
    </div>
  );
}

export function Check({
  label,
  hint,
  ...p
}: Omit<ComponentProps<"input">, "type"> & { label: string; hint?: ReactNode }) {
  const id = useId();
  return (
    <div className="flex min-h-6 items-start gap-2">
      <input id={id} type="checkbox" className="mt-[3px] size-[14px] shrink-0 accent-[var(--ink)]" {...p} />
      <label htmlFor={id}>
        {label}
        {hint && <div className="text-12 text-faint">{hint}</div>}
      </label>
    </div>
  );
}

export function Segments<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className="flex h-7 w-fit border border-strong">
      {options.map((o) => (
        <label
          key={o.value}
          className="flex cursor-default items-center border-strong border-r px-3 text-muted last:border-r-0 hover:text-ink has-checked:bg-ink has-checked:font-semibold has-checked:text-ground has-focus-visible:outline-2 has-focus-visible:outline-[var(--focus)]"
        >
          <input
            type="radio"
            name={name}
            className="sr-only"
            checked={o.value === value}
            onChange={() => onChange(o.value)}
          />
          {o.label}
        </label>
      ))}
    </div>
  );
}

export function ErrorNotice({ error, action }: { error: AppError; action?: ReactNode }) {
  return (
    <div role="alert" className="notice notice-danger">
      <IconAlertTriangle size={16} className="mt-px shrink-0 text-danger" />
      <div className="min-w-0 flex-1">
        <div className="selectable break-words">{error.message}</div>
        {error.hint && <div className="mt-0.5 text-muted">{error.hint}</div>}
        {error.detail && error.detail !== error.message && (
          <details className="mt-1 text-12">
            <summary className="w-fit text-muted hover:text-ink">Technical detail</summary>
            <pre tabIndex={0} className="selectable code-block mt-1 max-h-40 overflow-auto text-muted">
              {error.detail}
            </pre>
            <button
              type="button"
              className="text-muted underline"
              onClick={() => copyText(error.detail ?? "")}
            >
              Copy detail
            </button>
          </details>
        )}
        {action && <div className="mt-2 flex gap-2">{action}</div>}
      </div>
    </div>
  );
}

export const Spinner = ({ size = 14 }: { size?: number }) => (
  <IconLoader2 size={size} className="spin" aria-hidden />
);

/** A 1 px rule with a wider grab area. Arrow keys move it too. */
export function Splitter({
  axis,
  label,
  onMove,
}: {
  axis: "x" | "y";
  label: string;
  onMove: (delta: number) => void;
}) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: an hr cannot take focus or be dragged
    <div
      role="separator"
      aria-label={label}
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      aria-valuenow={0}
      tabIndex={0}
      className={cx(
        "relative z-10 shrink-0 bg-line hover:bg-strong",
        axis === "x"
          ? "w-px cursor-col-resize before:absolute before:-inset-x-[3px] before:inset-y-0"
          : "h-px cursor-row-resize before:absolute before:inset-x-0 before:-inset-y-[3px]",
      )}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        let last = axis === "x" ? e.clientX : e.clientY;
        const el = e.currentTarget;
        const go = (m: PointerEvent) => {
          const now = axis === "x" ? m.clientX : m.clientY;
          onMove(now - last);
          last = now;
        };
        el.addEventListener("pointermove", go);
        el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", go), {
          once: true,
        });
      }}
      onKeyDown={(e) => {
        const back = axis === "x" ? "ArrowLeft" : "ArrowUp";
        const on = axis === "x" ? "ArrowRight" : "ArrowDown";
        if (e.key === back || e.key === on) {
          e.preventDefault();
          onMove(e.key === back ? -16 : 16);
        }
      }}
    />
  );
}
