// SPDX-License-Identifier: Apache-2.0
import { useApp } from "../store";
import { PhoneIcon, QrIcon, WarningIcon } from "./Icons";
import { Wordmark } from "./Header";

const STEPS = [
  { icon: QrIcon, text: "On your computer, open Boom Box and click Connect phone." },
  { icon: PhoneIcon, text: "Point this phone's camera at the QR code and open the link." },
];

/** Shown when this browser has no valid token. */
export function NotPaired() {
  const pairingIn = useApp((s) => s.pairingIn);

  return (
    <main className="safe-x flex min-h-dvh items-center justify-center pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)]">
      <div className="animate-rise w-full max-w-sm py-10">
        <h1 className="sr-only">Boom Box</h1>
        <Wordmark />

        {pairingIn.phase === "working" ? (
          <div className="mt-10" role="status">
            <div className="size-10 animate-spin rounded-full border-4 border-surface-3 border-t-accent" aria-hidden="true" />
            <h2 className="mt-6 text-2xl font-bold tracking-tight">Pairing with your computer…</h2>
            <p className="mt-2 text-muted">This takes a second.</p>
          </div>
        ) : (
          <>
            <h2 className="mt-10 text-[28px] leading-tight font-bold tracking-tight">
              Let's connect this device
            </h2>
            <p className="mt-3 text-muted">
              Boom Box sends every app's sound to the speaker or headphones you pick. To control it from here,
              pair this device once.
            </p>

            {pairingIn.phase === "failed" && (
              <div role="alert" className="mt-6 flex gap-3 rounded-2xl border border-danger/40 bg-danger/10 p-4 text-sm">
                <WarningIcon size={18} className="mt-0.5 shrink-0 text-danger" />
                <p>{pairingIn.message}</p>
              </div>
            )}

            <ol className="mt-8 space-y-3">
              {STEPS.map(({ icon: Icon, text }, i) => (
                <li key={text} className="flex items-start gap-4 rounded-2xl border border-line bg-surface p-4 shadow-card">
                  <span className="grid size-10 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent">
                    <Icon size={20} />
                  </span>
                  <span className="pt-0.5">
                    <span className="block text-xs font-bold tracking-[0.12em] text-faint uppercase">Step {i + 1}</span>
                    <span className="mt-0.5 block text-[15px] leading-snug">{text}</span>
                  </span>
                </li>
              ))}
            </ol>

            <p className="mt-8 text-sm text-faint">
              Were you paired before? The computer may have removed this device. Scan a new code to reconnect.
            </p>
          </>
        )}
      </div>
    </main>
  );
}
