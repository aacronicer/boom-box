// SPDX-License-Identifier: Apache-2.0
// The radio band across the top of the boom box: name plate, tuning dial
// (which shows the computer's name and the link status) and the PAIR key.

import { requestPairing } from "../lib/client";
import type { ConnectionStatus } from "../lib/connection";
import { useFx } from "../lib/decor";
import { useApp } from "../store";
import { Badge, Dial } from "./Boombox";
import { QrIcon } from "./Icons";

const STATUS: Record<ConnectionStatus, { legend: string; lamp: string }> = {
  online: { legend: "On air", lamp: "lamp-rec" },
  connecting: { legend: "Tuning", lamp: "lamp-vfd lamp-blink" },
  offline: { legend: "Link lost", lamp: "lamp-off lamp-blink" },
  unpaired: { legend: "Not paired", lamp: "" },
};

/** The dial's display line: status lamp, legend, and the computer's name. */
export function DialReadout({ status, name }: { status: ConnectionStatus; name: string | null }) {
  const { legend, lamp } = STATUS[status];
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2" role="status">
      <span className={`lamp ${lamp}`} aria-hidden="true" />
      <span className="legend shrink-0 text-[11px] text-ink-2">{legend}</span>
      {name && <span className="vfd min-w-0 truncate text-[14px] leading-none">{name}</span>}
    </span>
  );
}

export function Header() {
  const status = useApp((s) => s.status);
  const serverName = useApp((s) => s.serverName);
  const [fx, setFx] = useFx();

  return (
    <header className="grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-3 sm:grid-cols-[auto_minmax(0,1fr)_auto]">
      <h1 className="sr-only">Boom Box</h1>
      <Badge />
      <div className="flex items-center gap-2 justify-self-end sm:order-last">
        <button
          type="button"
          aria-pressed={fx}
          onClick={() => setFx(!fx)}
          className="key px-3"
          title={fx ? "Animation on: reels and needles keep moving (uses more CPU)" : "Animation off: turn on moving reels and needles (uses more CPU)"}
        >
          <span className={`lamp ${fx ? "lamp-vfd" : ""}`} aria-hidden="true" />
          FX
          <span className="sr-only"> (continuous animation)</span>
        </button>
        <button type="button" onClick={requestPairing} disabled={status !== "online"} className="key">
          <QrIcon size={18} />
          Pair<span className="hidden min-[400px]:inline"> phone</span>
        </button>
      </div>
      <div className="col-span-2 min-w-0 sm:col-span-1">
        <Dial tuned={status === "online"}>
          <DialReadout status={status} name={serverName} />
        </Dial>
      </div>
    </header>
  );
}
