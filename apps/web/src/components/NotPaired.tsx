// SPDX-License-Identifier: Apache-2.0
// Shown when this browser has no valid token: the boom box, switched off,
// with the pairing steps on the console.

import { isInstalled } from "../lib/install";
import { useApp } from "../store";
import { Badge, BoomboxShell, Dial, Panel, VuMeters } from "./Boombox";
import { DialReadout } from "./Header";
import { ScanKey } from "./ScanKey";

const STEPS = [
  "On your computer, open Boom Box and press Pair phone.",
  "Point this phone's camera at the QR code and open the link.",
];

/** In the home-screen app the camera-app route would leave the app: scan from here instead. */
const APP_STEPS = [
  "On your computer, open Boom Box and press Pair phone.",
  "Press Scan QR below and take a photo of the code.",
];

export function NotPaired() {
  const pairingIn = useApp((s) => s.pairingIn);
  const working = pairingIn.phase === "working";
  const app = isInstalled();

  const top = (
    <div className="flex min-w-0 flex-col gap-3">
      <h1 className="sr-only">Boom Box</h1>
      <Badge />
      <Dial tuned={false}>
        <DialReadout status={working ? "connecting" : "unpaired"} name={working ? "Pairing…" : null} />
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
                  {app ? "Scan the code on your computer" : "Connect this phone"}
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

                <ol className="mt-5 divide-y divide-rule">
                  {(app ? APP_STEPS : STEPS).map((text, i) => (
                    <li key={text} className="flex items-baseline gap-4 py-3.5">
                      <span className="vfd text-[14px]">{String(i + 1).padStart(2, "0")}</span>
                      <span className="text-[15px] leading-snug">{text}</span>
                    </li>
                  ))}
                </ol>

                {/* Already have Boom Box on the home screen? Scan from here, no browser trip. */}
                {app ? (
                  <div className="mt-5">
                    <ScanKey className="key-main h-12 w-full text-[15px]" />
                  </div>
                ) : (
                  <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-3 border-t border-rule pt-4">
                    <ScanKey className="key-main" />
                    <p className="min-w-[12rem] flex-1 text-[13px] leading-snug text-ink-2">
                      Using the Boom Box app on this phone? Press Scan QR and take a photo of the code.
                    </p>
                  </div>
                )}

                <p className="mt-4 text-[13px] text-ink-2">
                  Were you paired before? The computer may have removed this phone. Scan a new code to reconnect.
                </p>
              </>
            )}
          </div>
        </Panel>
      </main>
    </BoomboxShell>
  );
}
