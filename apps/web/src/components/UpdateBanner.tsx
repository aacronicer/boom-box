// SPDX-License-Identifier: Apache-2.0
// Shown when the core and this page speak different protocol versions. It
// can't be dismissed: until the mismatch is fixed, some things won't work.

import { useApp } from "../store";
import { ResetIcon, WarningIcon } from "./Icons";

export function UpdateBanner() {
  const mismatch = useApp((s) => s.mismatch);
  if (!mismatch) return null;
  const pageStale = mismatch === "core_newer";

  return (
    <div className="safe-x border-b border-warn/30 bg-warn/12" role="alert">
      <div className="mx-auto flex max-w-6xl items-center gap-3 py-2">
        <p className="flex min-w-0 flex-1 items-start gap-2 py-1 text-sm font-medium">
          <WarningIcon size={16} className="mt-0.5 shrink-0 text-warn" />
          <span className="min-w-0 break-words">
            {pageStale
              ? "This page is out of date. Reload it."
              : "Boom Box was updated. Quit it from the tray icon and open it again."}
          </span>
        </p>
        {pageStale && (
          <button
            type="button"
            onClick={() => window.location.reload()}
            className="inline-flex h-11 shrink-0 items-center gap-2 rounded-full bg-text px-4 text-sm font-semibold text-bg shadow-card transition hover:opacity-90 active:scale-95"
          >
            <ResetIcon size={16} />
            Reload
          </button>
        )}
      </div>
    </div>
  );
}
