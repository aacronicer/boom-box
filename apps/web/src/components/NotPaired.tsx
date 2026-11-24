// SPDX-License-Identifier: Apache-2.0
import { useApp } from "../store";
import { Wordmark } from "./Header";

const STEPS = [
  "On your computer, open Boom Box and choose Pair phone.",
  "Point this phone's camera at the QR code and open the link.",
];

/** Shown when this browser has no valid token. */
export function NotPaired() {
  const pairingIn = useApp((s) => s.pairingIn);
  const working = pairingIn.phase === "working";

  return (
    <main className="safe-x flex min-h-dvh items-center justify-center pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)]">
      <div className="animate-fade w-full max-w-sm py-10">
        <h1 className="sr-only">Boom Box</h1>
        <Wordmark led={working ? "led-amber led-blink" : ""}>
          <span className="legend pl-[18px] text-[12px] text-ink-2">{working ? "Pairing" : "Not paired"}</span>
        </Wordmark>

        <div className="mt-8 border-t border-rule pt-6">
          {working ? (
            <div role="status">
              <h2 className="text-[22px] leading-tight font-semibold">Pairing with your computer…</h2>
              <p className="mt-2 text-[15px] text-ink-2">This takes a second.</p>
            </div>
          ) : (
            <>
              <h2 className="text-[22px] leading-tight font-semibold">Connect this phone</h2>
              <p className="mt-2 text-[15px] text-ink-2">
                Boom Box sends every app's sound to the speaker or headphones you pick. Pair this device once to
                control it from here.
              </p>

              {pairingIn.phase === "failed" && (
                <div role="alert" className="mt-6 flex items-start gap-3 border-l-2 border-led-red bg-well px-3 py-3 text-[13px]">
                  <span className="led led-red mt-[5px]" aria-hidden="true" />
                  <p>{pairingIn.message}</p>
                </div>
              )}

              <ol className="mt-6 divide-y divide-rule border-y border-rule">
                {STEPS.map((text, i) => (
                  <li key={text} className="flex items-baseline gap-4 py-3.5">
                    <span className="readout text-[13px] text-ink-2">{String(i + 1).padStart(2, "0")}</span>
                    <span className="text-[15px] leading-snug">{text}</span>
                  </li>
                ))}
              </ol>

              <p className="mt-6 text-[13px] text-ink-2">
                Were you paired before? The computer may have removed this device. Scan a new code to reconnect.
              </p>
            </>
          )}
        </div>
      </div>
    </main>
  );
}
