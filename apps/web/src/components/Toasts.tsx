// SPDX-License-Identifier: Apache-2.0
import type { NoticeLevel } from "@boombox/protocol";
import { useEffect } from "react";

import { type Toast, useApp } from "../store";
import { CloseIcon, InfoIcon, WarningIcon } from "./Icons";

const LIFETIME: Record<NoticeLevel, number> = { info: 4500, warning: 6500, error: 8000 };

const TONE: Record<NoticeLevel, string> = {
  info: "text-accent",
  warning: "text-warn",
  error: "text-danger",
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
      className="animate-rise pointer-events-auto flex w-full items-start gap-3 rounded-2xl border border-line-strong bg-surface-2/95 py-2 pr-1.5 pl-4 shadow-lift backdrop-blur-xl"
    >
      <span className={`mt-2.5 shrink-0 ${TONE[toast.level]}`}>
        {toast.level === "info" ? <InfoIcon size={18} /> : <WarningIcon size={18} />}
      </span>
      <p className="min-w-0 flex-1 py-2 text-sm leading-snug">{toast.text}</p>
      <button
        type="button"
        onClick={() => dismiss(toast.id)}
        className="grid size-11 shrink-0 place-items-center rounded-full text-muted hover:bg-surface-3 hover:text-text"
        aria-label="Dismiss"
      >
        <CloseIcon size={16} />
      </button>
    </li>
  );
}

/** Bottom-of-screen toasts; `lifted` moves them above the move banner. */
export function Toasts({ lifted }: { lifted: boolean }) {
  const toasts = useApp((s) => s.toasts);
  return (
    <ol
      aria-label="Notifications"
      className={`safe-x pointer-events-none fixed inset-x-0 z-50 mx-auto flex max-w-md flex-col gap-2 transition-[bottom] ${
        lifted ? "bottom-[calc(6rem+env(safe-area-inset-bottom))]" : "bottom-[calc(1rem+env(safe-area-inset-bottom))]"
      }`}
    >
      {toasts.map((t) => (
        <ToastItem key={t.id} toast={t} />
      ))}
    </ol>
  );
}
