// SPDX-License-Identifier: Apache-2.0
import { useEffect, useRef, useState } from "react";

import type { FirewallStatus } from "@boombox/protocol";

import { command, requestPairing } from "../lib/client";
import { formatCountdown } from "../lib/format";
import { isHomeScreenApp } from "../lib/install";
import { useNow } from "../lib/useNow";
import { useApp } from "../store";
import { CheckIcon, CloseIcon, CopyIcon, WifiIcon } from "./Icons";
import { Sheet } from "./Sheet";

/** Give up waiting for the core's `pairing` answer after this long. */
const LOADING_TIMEOUT_MS = 10_000;

const FIREWALL_NAME: Record<FirewallStatus["kind"], string> = {
  ufw: "firewall (ufw)",
  firewalld: "firewall (firewalld)",
  windows: "Windows firewall",
};

/** The desktop window talks to the core over loopback; only it may change the firewall. */
const onThisComputer = () => ["127.0.0.1", "localhost", "[::1]"].includes(window.location.hostname);

/**
 * A firewall that blocks (or may block) phones, with a key to let them in
 * through the system's own password prompt.
 */
function FirewallNotice({ firewall }: { firewall: FirewallStatus }) {
  const [busy, setBusy] = useState(false);
  if (firewall.phones_allowed === true) return null;
  const name = FIREWALL_NAME[firewall.kind];
  const allow = async () => {
    setBusy(true);
    const ok = await command({ type: "allow_phones" });
    setBusy(false);
    if (ok) {
      useApp.getState().toast("info", "Phones on this network can reach Boom Box now.");
      requestPairing();
    }
  };
  return (
    <div role="status" className="border-l-2 border-lamp-off bg-[#050506] px-3 py-2.5 text-[13px] leading-snug">
      <p className="flex items-start gap-2.5">
        <span className="lamp lamp-off mt-[5px]" aria-hidden="true" />
        <span>
          {firewall.phones_allowed === false
            ? `This computer's ${name} blocks phones.`
            : `This computer's ${name} is on and may block phones.`}
        </span>
      </p>
      {onThisComputer() ? (
        <button type="button" disabled={busy} onClick={() => void allow()} className="key mt-2.5 w-full">
          {busy ? "Waiting for permission…" : "Allow phones on this network"}
        </button>
      ) : (
        <p className="mt-1.5 text-ink-2">Open Pair phone on the computer itself to let phones in.</p>
      )}
    </div>
  );
}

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
            Scan with the phone's camera and open the link. Already have the Boom Box app on the phone? Press
            Scan QR in it.
          </p>
        </div>
        <button ref={closeRef} type="button" onClick={close} className="key key-square key-ghost" aria-label="Close">
          <CloseIcon size={18} />
        </button>
      </div>

      {/* Same network first: it's the one thing pairing can't work without. */}
      <div className="mx-5 mt-4 space-y-2.5">
        {pairing.status === "ready" && !pairing.onNetwork ? (
          <p role="alert" className="flex items-start gap-2.5 border-l-2 border-lamp-off bg-[#050506] px-3 py-2.5 text-[13px] leading-snug">
            <span className="lamp lamp-off mt-[5px]" aria-hidden="true" />
            <span>This computer isn't connected to a network, so no phone can reach it. Connect to Wi-Fi first.</span>
          </p>
        ) : (
          <p className="flex items-start gap-2.5 border-l-2 border-vfd bg-[#050506] px-3 py-2.5 text-[13px] leading-snug">
            <WifiIcon size={16} className="mt-px shrink-0 text-vfd" />
            <span>The phone must be on the same Wi-Fi as this computer.</span>
          </p>
        )}
        {pairing.status === "ready" && pairing.firewall && <FirewallNotice firewall={pairing.firewall} />}
        {"paired" in pairing && pairing.paired && (
          <p role="status" className="flex items-start gap-2.5 border-l-2 border-lamp-on bg-[#050506] px-3 py-2.5 text-[13px] leading-snug">
            <span className="lamp lamp-on mt-[5px]" aria-hidden="true" />
            <span>
              <span className="font-semibold">{pairing.paired}</span> is paired.
              {isHomeScreenApp(pairing.paired)
                ? " All set: it opens straight to your speakers now."
                : " Added Boom Box to its home screen? Open it there and press Scan QR: this new code is for it."}
            </span>
          </p>
        )}
      </div>

      <div className="mt-4 flex justify-center px-5">
        <div className="relative grid size-56 place-items-center overflow-hidden rounded-[4px] border-[6px] border-[#efe7d2] bg-[var(--qr-bg)] shadow-[0_3px_8px_rgba(0,0,0,0.5)] p-3 sm:size-60">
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
          <div className="vfd-glass flex items-center gap-2 pl-3">
            <code className="vfd min-w-0 flex-1 truncate text-[12px] select-all">{pairing.url}</code>
            <button
              type="button"
              onClick={() => void copy(pairing.url)}
              className="key key-square key-ghost"
              aria-label={copied ? "Copied" : "Copy link"}
            >
              {copied ? <CheckIcon size={16} /> : <CopyIcon size={16} />}
            </button>
          </div>
          {!expired && (
            <p className="flex flex-wrap items-baseline justify-center gap-x-2.5 gap-y-1 text-center text-[13px] text-ink-2">
              <span>Or type this code in the app:</span>
              <span className="vfd text-[22px] tracking-[0.12em]" aria-label={pairing.pin.split("").join(" ")}>
                {pairing.pin.slice(0, 3)} {pairing.pin.slice(3)}
              </span>
            </p>
          )}
          {!expired && (
            <p className="flex items-center justify-center gap-2 text-ink-2" aria-live="off">
              <span className="legend text-[12px]">Expires in</span>
              <span className="vfd text-[15px]">{formatCountdown(remaining)}</span>
            </p>
          )}
        </div>
      )}

      {(expired || pairing.status === "failed") && (
        <button
          type="button"
          onClick={requestPairing}
          className="key key-main mx-5 mt-4 h-12 w-[calc(100%-2.5rem)] text-[15px]"
        >
          Make a new code
        </button>
      )}
    </Sheet>
  );
}
