// SPDX-License-Identifier: Apache-2.0
// Shown when the core and this page speak different protocol versions. It
// can't be dismissed: until the mismatch is fixed, some things won't work.

import { useApp } from "../store";
import { ResetIcon } from "./Icons";

export function UpdateBanner() {
  const mismatch = useApp((s) => s.mismatch);
  if (!mismatch) return null;
  const pageStale = mismatch === "core_newer";

  return (
    <div className="safe-x bg-amber text-amber-ink" role="alert">
      <div className="mx-auto flex max-w-[1120px] items-center gap-3 py-2">
        <p className="flex min-w-0 flex-1 items-baseline gap-3 py-1 text-[13px] font-medium">
          <span className="legend shrink-0">Update</span>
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
            className="btn border-amber-ink text-amber-ink hover:!bg-transparent"
          >
            <ResetIcon size={16} />
            Reload
          </button>
        )}
      </div>
    </div>
  );
}
