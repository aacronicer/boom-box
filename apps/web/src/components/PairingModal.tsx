// SPDX-License-Identifier: Apache-2.0
import { useEffect, useRef, useState } from "react";

import { requestPairing } from "../lib/client";
import { formatCountdown } from "../lib/format";
import { useNow } from "../lib/useNow";
import { useApp } from "../store";
import { CheckIcon, CloseIcon, CopyIcon } from "./Icons";
import { Sheet } from "./Sheet";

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
  const open = pairing.status !== "closed";
  const now = useNow(1000, pairing.status === "ready");
  const [copied, setCopied] = useState(false);

  const close = () => setPairing({ status: "closed" });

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
    <Sheet
      onClose={close}
      labelledBy="pair-title"
      describedBy="pair-desc"
      initialFocus={closeRef}
      className="max-h-[100dvh] max-w-sm overflow-y-auto pb-[calc(1.25rem+env(safe-area-inset-bottom))] sm:pb-5"
    >
      <div className="flex items-start gap-3 border-b border-rule py-3 pr-3 pl-5">
        <div className="min-w-0 flex-1 pt-1">
          <p className="legend text-[12px] text-ink-2" aria-hidden="true">
            Pair phone
          </p>
          <h2 id="pair-title" className="mt-1.5 text-[17px] leading-tight font-semibold">
            Connect a phone
          </h2>
          <p id="pair-desc" className="mt-1 text-[13px] text-ink-2">
            Scan with the phone's camera. It must be on the same Wi-Fi as this computer.
          </p>
        </div>
        <button ref={closeRef} type="button" onClick={close} className="btn btn-icon btn-quiet" aria-label="Close">
          <CloseIcon size={18} />
        </button>
      </div>

      <div className="mt-5 flex justify-center px-5">
        <div className="relative grid size-56 place-items-center overflow-hidden rounded-[2px] border border-rule-strong bg-[var(--qr-bg)] p-3 sm:size-60">
          {pairing.status === "ready" ? (
            <img
              src={qrSrc(pairing.qrSvg)}
              alt={`QR code for ${pairing.url}`}
              className={`size-full transition ${expired ? "opacity-15 blur-sm" : ""}`}
              draggable={false}
            />
          ) : pairing.status === "failed" ? (
            <p className="px-4 text-center text-[13px] font-medium text-[#5b2330]">{pairing.message}</p>
          ) : (
            <div className="size-full animate-pulse bg-black/5" aria-label="Making a code…" role="img" />
          )}
          {expired && (
            <div className="absolute inset-0 grid place-items-center">
              <span className="legend bg-[#17161c] px-3 py-2 text-white">Code expired</span>
            </div>
          )}
        </div>
      </div>

      {pairing.status === "ready" && (
        <div className="mt-4 space-y-3 px-5">
          <div className="flex items-center gap-2 rounded-[2px] border border-rule bg-well pl-3">
            <code className="readout min-w-0 flex-1 truncate text-[12px] text-ink-2 select-all">{pairing.url}</code>
            <button
              type="button"
              onClick={() => void copy(pairing.url)}
              className="btn btn-icon btn-quiet"
              aria-label={copied ? "Copied" : "Copy link"}
            >
              {copied ? <CheckIcon size={16} /> : <CopyIcon size={16} />}
            </button>
          </div>
          {!expired && (
            <p className="flex items-center justify-center gap-2 text-ink-2" aria-live="off">
              <span className="legend text-[12px]">Expires in</span>
              <span className="readout text-[14px] text-ink">{formatCountdown(remaining)}</span>
            </p>
          )}
        </div>
      )}

      {(expired || pairing.status === "failed") && (
        <button
          type="button"
          onClick={requestPairing}
          className="btn btn-primary mx-5 mt-4 h-12 w-[calc(100%-2.5rem)] text-[15px]"
        >
          Make a new code
        </button>
      )}
    </Sheet>
  );
}
