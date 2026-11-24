// SPDX-License-Identifier: Apache-2.0
import type { ReactNode } from "react";

import { requestPairing } from "../lib/client";
import type { ConnectionStatus } from "../lib/connection";
import { useApp } from "../store";
import { QrIcon } from "./Icons";
import { UpdateBanner } from "./UpdateBanner";

/** The power lamp next to the wordmark, and the status legend beside the server name. */
const STATUS: Record<ConnectionStatus, { legend: string; led: string }> = {
  online: { legend: "Online", led: "led-amber" },
  connecting: { legend: "Connecting", led: "led-amber led-blink" },
  offline: { legend: "Link lost", led: "led-red led-blink" },
  unpaired: { legend: "Not paired", led: "" },
};

/** Power lamp + BOOM BOX, with an optional line underneath. */
export function Wordmark({ led = "led-amber", children }: { led?: string; children?: ReactNode }) {
  return (
    <span className="flex min-w-0 flex-col gap-1.5">
      <span className="flex items-center gap-2.5">
        <span className={`led ${led}`} aria-hidden="true" />
        <span className="font-legend text-[24px] leading-none font-bold tracking-[0.06em] uppercase" aria-hidden="true">
          Boom Box
        </span>
      </span>
      {children}
    </span>
  );
}

export function Header() {
  const status = useApp((s) => s.status);
  const serverName = useApp((s) => s.serverName);
  const { legend, led } = STATUS[status];

  return (
    <header className="sticky top-0 z-30 border-b border-rule bg-panel pt-[env(safe-area-inset-top)]">
      <h1 className="sr-only">Boom Box</h1>
      {/* Inside the sticky header so it stays in view while scrolling. */}
      <UpdateBanner />
      <div className="safe-x mx-auto flex h-[4.25rem] max-w-[1120px] items-center gap-3">
        <div className="min-w-0 flex-1">
          <Wordmark led={led}>
            <span className="flex min-w-0 items-center gap-2 pl-[18px] text-[12px] leading-none text-ink-2" role="status">
              {serverName && <span className="readout min-w-0 truncate">{serverName}</span>}
              {serverName && <span aria-hidden="true">·</span>}
              <span className="legend shrink-0 text-[12px]">{legend}</span>
            </span>
          </Wordmark>
        </div>
        <button type="button" onClick={requestPairing} disabled={status !== "online"} className="btn">
          <QrIcon size={18} />
          <span>
            Pair<span className="hidden min-[370px]:inline"> phone</span>
          </span>
        </button>
      </div>
    </header>
  );
}
