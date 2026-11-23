// SPDX-License-Identifier: Apache-2.0
import { useEffect, useRef, useState } from "react";

import { requestPairing } from "../lib/client";
import { formatCountdown } from "../lib/format";
import { useNow } from "../lib/useNow";
import { useApp } from "../store";
import { CheckIcon, CloseIcon, CopyIcon } from "./Icons";

/** Give up waiting for the core's `pairing` answer after this long. */
const LOADING_TIMEOUT_MS = 10_000;

/** The QR SVG comes from our own core; render it as an image, never as markup. */
function qrSrc(svg: string): string {
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export function PairingModal() {
  const pairing = useApp((s) => s.pairing);
  const setPairing = useApp((s) => s.setPairing);
  const closeRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const open = pairing.status !== "closed";
  const now = useNow(1000, pairing.status === "ready");
  const [copied, setCopied] = useState(false);

  const close = () => setPairing({ status: "closed" });

  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        useApp.getState().setPairing({ status: "closed" });
        return;
      }
      // Keep Tab inside the dialog (aria-modal alone doesn't stop focus).
      const dialog = dialogRef.current;
      if (e.key !== "Tab" || !dialog) return;
      const focusable = [...dialog.querySelectorAll<HTMLElement>("button:not(:disabled), [href], [tabindex]:not([tabindex='-1'])")];
      const first = focusable[0];
      const last = focusable.at(-1);
      if (!first || !last) return;
      const active = document.activeElement;
      if (e.shiftKey && (active === first || !dialog.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !dialog.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      previous?.focus?.();
    };
  }, [open]);

  useEffect(() => {
    if (pairing.status !== "loading") return;
    const t = setTimeout(() => {
      const s = useApp.getState();
      if (s.pairing.status === "loading") {
        s.setPairing({ status: "failed", message: "Boom Box didn't answer. Try again." });
      }
    }, LOADING_TIMEOUT_MS);
    return () => clearTimeout(t);
  }, [pairing]);

  if (!open) return null;

  const remaining = pairing.status === "ready" ? pairing.expiresAt - now : 0;
  const expired = pairing.status === "ready" && remaining <= 0;

  const copy = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard needs a secure context; the URL is still selectable.
    }
  };

  return (
    <div className="fixed inset-0 z-[60] flex items-end justify-center sm:items-center sm:p-6">
      <div className="animate-fade absolute inset-0 bg-black/55 backdrop-blur-sm" onClick={close} aria-hidden="true" />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="pair-title"
        aria-describedby="pair-desc"
        className="animate-rise relative max-h-[100dvh] w-full max-w-sm overflow-y-auto overscroll-contain rounded-t-[1.75rem] border border-line-strong bg-surface p-6 pb-[calc(1.5rem+env(safe-area-inset-bottom))] shadow-lift sm:rounded-[1.75rem] sm:pb-6"
      >
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            <h2 id="pair-title" className="text-xl font-bold tracking-tight">
              Connect a phone
            </h2>
            <p id="pair-desc" className="mt-1 text-sm text-muted">
              Scan with the phone's camera. It must be on the same Wi-Fi as this computer.
            </p>
          </div>
          <button
            ref={closeRef}
            type="button"
            onClick={close}
            className="-mt-2 -mr-2 grid size-11 shrink-0 place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-text"
            aria-label="Close"
          >
            <CloseIcon size={18} />
          </button>
        </div>

        <div className="mt-4 flex justify-center">
          <div className="relative grid size-56 place-items-center sm:size-60 overflow-hidden rounded-3xl bg-[var(--qr-bg)] p-3 shadow-card ring-1 ring-line">
            {pairing.status === "ready" ? (
              <img
                src={qrSrc(pairing.qrSvg)}
                alt={`QR code for ${pairing.url}`}
                className={`size-full transition ${expired ? "opacity-15 blur-sm" : ""}`}
                draggable={false}
              />
            ) : pairing.status === "failed" ? (
              <p className="px-4 text-center text-sm font-medium text-[#5b2330]">{pairing.message}</p>
            ) : (
              <div className="size-full animate-pulse rounded-2xl bg-black/5" aria-label="Making a code…" role="img" />
            )}
            {expired && (
              <div className="absolute inset-0 grid place-items-center">
                <span className="rounded-full bg-[#17161c] px-3 py-1.5 text-sm font-semibold text-white">Code expired</span>
              </div>
            )}
          </div>
        </div>

        {pairing.status === "ready" && (
          <div className="mt-5 space-y-3">
            <div className="flex items-center gap-2 rounded-2xl bg-surface-2 p-1 pl-3 ring-1 ring-line">
              <code className="min-w-0 flex-1 truncate font-mono text-xs text-muted select-all">{pairing.url}</code>
              <button
                type="button"
                onClick={() => void copy(pairing.url)}
                className="grid size-11 shrink-0 place-items-center rounded-xl text-muted hover:bg-surface-3 hover:text-text"
                aria-label={copied ? "Copied" : "Copy link"}
              >
                {copied ? <CheckIcon size={16} className="text-ok" /> : <CopyIcon size={16} />}
              </button>
            </div>
            {!expired && (
              <p className="text-center text-sm text-muted" aria-live="off">
                Expires in <span className="font-semibold text-text tabular-nums">{formatCountdown(remaining)}</span>
              </p>
            )}
          </div>
        )}

        {(expired || pairing.status === "failed") && (
          <button
            type="button"
            onClick={requestPairing}
            className="mt-4 h-12 w-full rounded-full bg-accent font-semibold text-accent-ink transition hover:bg-accent-strong active:scale-[0.98]"
          >
            Make a new code
          </button>
        )}
      </div>
    </div>
  );
}
