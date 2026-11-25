// SPDX-License-Identifier: Apache-2.0
// Shown when this browser has no valid token: the boom box, switched off,
// with the ways to pair on the console.
//
// The phone already knows which computer it belongs to (it opened this page
// from it), so the main way needs no camera: CONNECT asks the computer, and
// someone presses Allow there. Typing the 6-digit code and scanning a photo
// of the QR are the fallbacks.

import { type FormEvent, useEffect, useState } from "react";

import { cancelApproval, pairByApproval, pairWithDigits } from "../lib/client";
import { formatCountdown } from "../lib/format";
import { isInstalled } from "../lib/install";
import { cleanPin, readServerName, serverName } from "../lib/session";
import { useNow } from "../lib/useNow";
import { useApp } from "../store";
import { Badge, BoomboxShell, Dial, Panel, VuMeters } from "./Boombox";
import { DialReadout } from "./Header";
import { ScanKey } from "./ScanKey";

/** The computer's name, for "Connect to pop-os"; known before pairing. */
function useServerName(): string | null {
  const [name, setName] = useState<string | null>(() => readServerName());
  useEffect(() => {
    let live = true;
    void serverName().then((n) => live && n && setName(n));
    return () => {
      live = false;
    };
  }, []);
  return name;
}

function CodeForm() {
  const [pin, setPin] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (pin.length === 6) void pairWithDigits(pin);
  };
  return (
    // noValidate: the box shows "123 456" (spaced for reading); the digits are
    // checked here, so the browser's own check must not block the submit.
    <form onSubmit={submit} noValidate className="mt-3 flex gap-2">
      <label className="sr-only" htmlFor="pair-pin">
        6-digit code from your computer
      </label>
      <input
        id="pair-pin"
        // A plain text field with a number pad: type=number drops leading zeros.
        inputMode="numeric"
        autoComplete="one-time-code"
        placeholder="000 000"
        value={pin.length > 3 ? `${pin.slice(0, 3)} ${pin.slice(3)}` : pin}
        onChange={(e) => setPin(cleanPin(e.currentTarget.value))}
        className="vfd-glass vfd h-12 min-w-0 flex-1 px-3 text-center text-[22px] tracking-[0.18em] outline-none placeholder:text-ink-2/40"
      />
      <button type="submit" className="key key-main h-12 px-5" disabled={pin.length !== 6}>
        Pair
      </button>
    </form>
  );
}

/** CONNECT, then the fallbacks: type the code, scan the QR. */
function Ways({ server, lead }: { server: string | null; lead: boolean }) {
  const pairingIn = useApp((s) => s.pairingIn);
  const [typing, setTyping] = useState(false);
  const waiting = pairingIn.phase === "waiting";
  const now = useNow(1000, waiting);
  const computer = server ?? "your computer";

  if (waiting) {
    return (
      <div role="status" className="vfd-glass mt-5 px-4 py-4">
        <p className="flex items-center gap-2.5">
          <span className="lamp lamp-vfd lamp-blink" aria-hidden="true" />
          <span className="vfd text-[13px] tracking-[0.06em] uppercase">Waiting for {computer}</span>
        </p>
        <p className="mt-2 text-[15px] leading-snug">
          On your computer, press <span className="font-semibold">Allow</span> to let this phone in.
        </p>
        <p className="mt-1 text-[13px] text-ink-2">
          Boom Box must be open there. Expires in <span className="vfd">{formatCountdown(pairingIn.expiresAt - now)}</span>.
        </p>
        <button type="button" className="key mt-3 w-full" onClick={cancelApproval}>
          Cancel
        </button>
      </div>
    );
  }

  return (
    <div className={lead ? "mt-5" : "mt-5 border-t border-rule pt-4"}>
      {!lead && <p className="legend mb-3 text-[11px] text-ink-2">Or, from this phone</p>}
      <button type="button" className={`key h-12 w-full text-[15px] ${lead ? "key-main" : ""}`} onClick={() => void pairByApproval()}>
        Connect to {computer}
      </button>
      <p className="mt-2 text-[13px] text-ink-2">Your computer asks you to allow this phone. No camera needed.</p>

      <div className="mt-4 grid grid-cols-2 gap-2">
        <button type="button" className="key" aria-expanded={typing} onClick={() => setTyping((t) => !t)}>
          Type code
        </button>
        <ScanKey />
      </div>
      {typing && <CodeForm />}
      <p className="mt-3 text-[13px] text-ink-2">
        The code and the QR are in Boom Box on your computer, under Pair phone.
      </p>
    </div>
  );
}

export function NotPaired() {
  const pairingIn = useApp((s) => s.pairingIn);
  const working = pairingIn.phase === "working";
  const app = isInstalled();
  const server = useServerName();

  const top = (
    <div className="flex min-w-0 flex-col gap-3">
      <h1 className="sr-only">Boom Box</h1>
      <Badge />
      <Dial tuned={false}>
        <DialReadout status={working || pairingIn.phase === "waiting" ? "connecting" : "unpaired"} name={working ? "Pairing…" : server} />
      </Dial>
    </div>
  );

  return (
    <BoomboxShell top={top}>
      <VuMeters live={false} />
      <main className="mx-auto w-full max-w-lg">
        <Panel id="pair-steps" title={working ? "Pairing" : "Not paired"} note="Phone remote">
          <div className="py-5">
            {working ? (
              <div role="status">
                <h2 className="text-[20px] leading-tight font-semibold">Pairing with your computer…</h2>
                <p className="mt-2 text-[15px] text-ink-2">This takes a second.</p>
              </div>
            ) : (
              <>
                <h2 className="text-[20px] leading-tight font-semibold">
                  {app ? `Connect to ${server ?? "your computer"}` : "Connect this phone"}
                </h2>
                <p className="mt-2 text-[15px] text-ink-2">
                  Boom Box sends every app's sound to the speaker or headphones you pick. Pair this phone once to
                  control it from here.
                </p>

                {pairingIn.phase === "failed" && (
                  <div role="alert" className="mt-5 flex items-start gap-3 border-l-2 border-lamp-off bg-[#050506] px-3 py-3 text-[13px]">
                    <span className="lamp lamp-off mt-[5px]" aria-hidden="true" />
                    <p>{pairingIn.message}</p>
                  </div>
                )}

                {/* In a browser tab the camera app's link is the quickest way; the
                    home-screen app can't use it without leaving itself. */}
                {!app && (
                  <ol className="mt-5 divide-y divide-rule">
                    {[
                      "On your computer, open Boom Box and press Pair phone.",
                      "Point this phone's camera at the QR code and open the link.",
                    ].map((text, i) => (
                      <li key={text} className="flex items-baseline gap-4 py-3.5">
                        <span className="vfd text-[14px]">{String(i + 1).padStart(2, "0")}</span>
                        <span className="text-[15px] leading-snug">{text}</span>
                      </li>
                    ))}
                  </ol>
                )}

                <Ways server={server} lead={app} />
              </>
            )}
          </div>
        </Panel>
      </main>
    </BoomboxShell>
  );
}
