// SPDX-License-Identifier: Apache-2.0
import type { ReactNode } from "react";

import { requestPairing } from "../lib/client";
import type { ConnectionStatus } from "../lib/connection";
import { useApp } from "../store";
import { LogoMark, QrIcon } from "./Icons";
import { UpdateBanner } from "./UpdateBanner";

const STATUS: Record<ConnectionStatus, { label: string; dot: string }> = {
  online: { label: "Connected", dot: "bg-ok" },
  connecting: { label: "Connecting…", dot: "bg-warn animate-pulse-dot" },
  offline: { label: "Reconnecting…", dot: "bg-danger animate-pulse-dot" },
  unpaired: { label: "Not paired", dot: "bg-faint" },
};

export function Wordmark({ children }: { children?: ReactNode }) {
  return (
    <span className="flex min-w-0 items-center gap-2.5">
      <LogoMark size={34} />
      <span className="flex min-w-0 flex-col gap-1">
        <span className="text-[19px] leading-none font-black tracking-[-0.04em]" aria-hidden="true">
          Boom <span className="text-accent">Box</span>
        </span>
        {children}
      </span>
    </span>
  );
}

export function Header() {
  const status = useApp((s) => s.status);
  const serverName = useApp((s) => s.serverName);
  const { label, dot } = STATUS[status];
  const text = status === "online" && serverName ? serverName : label;

  return (
    <header className="sticky top-0 z-30 border-b border-line bg-bg/90 pt-[env(safe-area-inset-top)] backdrop-blur-xl backdrop-saturate-150">
      <h1 className="sr-only">Boom Box</h1>
      {/* Inside the sticky header so it stays in view while scrolling. */}
      <UpdateBanner />
      <div className="safe-x mx-auto flex h-16 max-w-6xl items-center gap-3">
        <div className="min-w-0 flex-1">
          <Wordmark>
            <span className="flex min-w-0 items-center gap-1.5 text-xs leading-none text-muted" role="status">
              <span className={`size-1.5 shrink-0 rounded-full ${dot}`} aria-hidden="true" />
              <span className="truncate">
                <span className="sr-only">{status === "online" ? "Connected to " : ""}</span>
                {text}
              </span>
            </span>
          </Wordmark>
        </div>
        <button
          type="button"
          onClick={requestPairing}
          disabled={status !== "online"}
          className="inline-flex h-11 shrink-0 items-center gap-2 rounded-full bg-text px-4 text-sm font-semibold text-bg shadow-card transition hover:opacity-90 active:scale-95 disabled:opacity-40"
        >
          <QrIcon size={18} />
          <span>
            Connect<span className="hidden min-[360px]:inline"> phone</span>
          </span>
        </button>
      </div>
    </header>
  );
}
