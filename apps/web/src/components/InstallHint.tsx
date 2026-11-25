// SPDX-License-Identifier: Apache-2.0
// "Put Boom Box on your home screen": shown on phones using it in a browser
// tab, until installed or dismissed. A real INSTALL key where the browser
// offers one (https); otherwise where the menu item is on this phone.

import { useInstall } from "../lib/install";
import { CloseIcon } from "./Icons";

export function InstallHint() {
  const install = useInstall();
  if (!install.offer) return null;
  return (
    <section aria-label="Install Boom Box" className="vfd-glass flex items-center gap-3 py-1.5 pr-1.5 pl-3">
      <span className="lamp lamp-vfd shrink-0" aria-hidden="true" />
      <div className="min-w-0 flex-1 py-1">
        <p className="vfd text-[12px] tracking-[0.06em] uppercase">Put Boom Box on your home screen</p>
        {!install.canPrompt && <p className="mt-0.5 text-[13px] leading-snug text-ink-2">{install.steps}</p>}
      </div>
      {install.canPrompt && (
        <button type="button" className="key key-main" onClick={() => void install.prompt()}>
          Install
        </button>
      )}
      <button type="button" className="key key-square key-ghost" onClick={install.dismiss} aria-label="Hide this tip">
        <CloseIcon size={16} />
      </button>
    </section>
  );
}
