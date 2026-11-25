// SPDX-License-Identifier: Apache-2.0
// Right after a phone pairs in its browser: "Get the Boom Box app". Steps to
// add it to the home screen on this phone (or the browser's own INSTALL), and
// what to do in the app after; or keep using the browser.

import { useRef } from "react";

import { afterInstall, useInstall } from "../lib/install";
import { useApp } from "../store";
import { CloseIcon } from "./Icons";
import { Sheet } from "./Sheet";

export function GetAppSheet() {
  const open = useApp((s) => s.getApp);
  const setOpen = useApp((s) => s.setGetApp);
  const install = useInstall();
  const closeRef = useRef<HTMLButtonElement>(null);
  if (!open) return null;

  const close = () => setOpen(false);
  const browserOnly = () => {
    install.dismiss();
    close();
  };
  const steps = [
    install.canPrompt ? "Press Install below." : install.steps,
    "Open Boom Box from your home screen.",
    afterInstall(install.platform) === "scan"
      ? "It opens on its own, not signed in yet: press Scan QR and take a photo of the new code on your computer."
      : "It's already connected to your computer.",
  ];

  return (
    <Sheet onClose={close} labelledBy="getapp-title" describedBy="getapp-desc" initialFocus={closeRef} className="max-w-sm pb-[calc(1.25rem+env(safe-area-inset-bottom))] sm:pb-5">
      <div className="flex items-start gap-3 border-b border-rule py-3 pr-3 pl-5">
        <div className="min-w-0 flex-1 pt-1">
          <p className="legend text-[12px] text-ink-2" aria-hidden="true">
            Paired
          </p>
          <h2 id="getapp-title" className="mt-1.5 text-[17px] leading-tight font-semibold">
            Get the Boom Box app
          </h2>
          <p id="getapp-desc" className="mt-1 text-[13px] text-ink-2">
            Put Boom Box on your home screen to open it like an app, full screen.
          </p>
        </div>
        <button ref={closeRef} type="button" onClick={close} className="key key-square key-ghost" aria-label="Close">
          <CloseIcon size={18} />
        </button>
      </div>

      <ol className="mx-5 mt-2 divide-y divide-rule">
        {steps.map((text, i) => (
          <li key={text} className="flex items-baseline gap-4 py-3">
            <span className="vfd text-[14px]">{String(i + 1).padStart(2, "0")}</span>
            <span className="text-[15px] leading-snug">{text}</span>
          </li>
        ))}
      </ol>

      <div className="mx-5 mt-3 flex flex-col gap-2">
        {install.canPrompt && (
          <button type="button" className="key key-main h-12 w-full text-[15px]" onClick={() => void install.prompt().then(close)}>
            Install
          </button>
        )}
        <button type="button" className={`key h-12 w-full text-[15px] ${install.canPrompt ? "" : "key-main"}`} onClick={close}>
          Done
        </button>
        <button type="button" className="key key-ghost w-full" onClick={browserOnly}>
          Keep using the browser
        </button>
      </div>
    </Sheet>
  );
}
