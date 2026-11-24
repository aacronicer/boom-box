// SPDX-License-Identifier: Apache-2.0
import type { NoticeLevel } from "@boombox/protocol";
import { useEffect } from "react";

import { type Toast, useApp } from "../store";
import { CloseIcon } from "./Icons";

const LIFETIME: Record<NoticeLevel, number> = { info: 4500, warning: 6500, error: 8000 };

/** The status lamp on each strip. */
const LED: Record<NoticeLevel, string> = {
  info: "led-green",
  warning: "led-amber",
  error: "led-red",
};

function ToastItem({ toast }: { toast: Toast }) {
  const dismiss = useApp((s) => s.dismissToast);
  useEffect(() => {
    const t = setTimeout(() => dismiss(toast.id), LIFETIME[toast.level]);
    return () => clearTimeout(t);
  }, [toast.id, toast.level, dismiss]);

  return (
    <li
      role={toast.level === "error" ? "alert" : "status"}
      className="animate-slide pointer-events-auto flex w-full items-start gap-3 rounded-[2px] border border-rule-strong bg-well py-1 pr-1 pl-3.5 shadow-[var(--sheet-shadow)]"
    >
      <span className={`led ${LED[toast.level]} mt-[17px]`} aria-hidden="true" />
      <p className="readout min-w-0 flex-1 py-3 text-[13px] leading-snug">{toast.text}</p>
      <button type="button" onClick={() => dismiss(toast.id)} className="btn btn-icon btn-quiet" aria-label="Dismiss">
        <CloseIcon size={16} />
      </button>
    </li>
  );
}

/** Bottom-of-screen toasts. */
export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  return (
    <ol
      aria-label="Notifications"
      className="safe-x pointer-events-none fixed inset-x-0 bottom-[calc(1rem+env(safe-area-inset-bottom))] z-50 mx-auto flex max-w-md flex-col gap-2"
    >
      {toasts.map((t) => (
        <ToastItem key={t.id} toast={t} />
      ))}
    </ol>
  );
}
