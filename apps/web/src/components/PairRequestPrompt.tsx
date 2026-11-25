// SPDX-License-Identifier: Apache-2.0
// "iPhone · Home screen app wants to control Boom Box": a device on the
// network asked to pair (no camera, no code). Shown on every paired screen;
// whoever answers first decides, the others' prompts close.

import { useRef, useState } from "react";

import { command } from "../lib/client";
import { formatCountdown } from "../lib/format";
import { useNow } from "../lib/useNow";
import { useApp } from "../store";
import { PhoneIcon } from "./Icons";
import { Sheet } from "./Sheet";

export function PairRequestPrompt() {
  const requests = useApp((s) => s.pairRequests);
  const now = useNow(1000, requests.length > 0);
  const [busy, setBusy] = useState(false);
  // Closed with Escape or a tap outside: hidden here, left to expire.
  const [hidden, setHidden] = useState<string[]>([]);
  const denyRef = useRef<HTMLButtonElement>(null);
  const req = requests.find((r) => r.expiresAt > now && !hidden.includes(r.id));
  if (!req) return null;

  const answer = async (allow: boolean) => {
    setBusy(true);
    await command({ type: "answer_pair_request", id: req.id, allow });
    setBusy(false);
  };

  return (
    <Sheet onClose={() => setHidden((h) => [...h, req.id])} labelledBy="pairreq-title" describedBy="pairreq-desc" initialFocus={denyRef} className="max-w-sm pb-[calc(1.25rem+env(safe-area-inset-bottom))] sm:pb-5">
      <div className="border-b border-rule px-5 py-3">
        <p className="legend text-[12px] text-ink-2" aria-hidden="true">
          Pairing request
        </p>
        <h2 id="pairreq-title" className="mt-1.5 text-[17px] leading-tight font-semibold">
          Let this phone in?
        </h2>
      </div>
      <div className="flex items-start gap-3 px-5 pt-4">
        <span className="grid size-11 shrink-0 place-items-center rounded-full bg-panel-2 text-vfd" aria-hidden="true">
          <PhoneIcon size={20} />
        </span>
        <p id="pairreq-desc" className="text-[15px] leading-snug">
          <span className="font-semibold">{req.name}</span> wants to control Boom Box.
          <span className="mt-1 block text-[13px] text-ink-2">
            From <span className="vfd text-[12px]">{req.address}</span> on your network. Only allow it if it's
            your phone. Expires in <span className="vfd text-[12px]">{formatCountdown(req.expiresAt - now)}</span>.
          </span>
        </p>
      </div>
      <div className="mx-5 mt-4 grid grid-cols-2 gap-2">
        <button ref={denyRef} type="button" className="key h-12" disabled={busy} onClick={() => void answer(false)}>
          Deny
        </button>
        <button type="button" className="key key-main h-12" disabled={busy} onClick={() => void answer(true)}>
          Allow
        </button>
      </div>
    </Sheet>
  );
}
