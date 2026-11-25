// SPDX-License-Identifier: Apache-2.0
// Memory: the saved routes, like the preset buttons on a radio.

import { command } from "../lib/client";
import { routeTargets } from "../lib/routing";
import { useApp } from "../store";
import { Panel } from "./Boombox";

export function SavedRoutes() {
  const routes = useApp((s) => s.routes);
  const devices = useApp((s) => s.devices);

  return (
    <Panel id="memory-title" title="Memory" note="Saved routes">
      {routes.length === 0 ? (
        <div className="py-5">
          <p className="vfd text-[13px] font-medium tracking-[0.06em] uppercase">No presets</p>
          <p className="mt-1.5 max-w-md text-[13px] text-ink-2">
            The speakers you pick are remembered per app, and used again the next time that app plays.
          </p>
        </div>
      ) : (
        <ul className="divide-y divide-rule">
          {routes.map((r, i) => {
            const targets = routeTargets(r, devices);
            return (
              <li key={r.app_id} className="flex min-h-14 items-center gap-3 py-2">
                <span className="vfd w-6 shrink-0 text-[13px]" aria-hidden="true">
                  {String(i + 1).padStart(2, "0")}
                </span>
                <p className="min-w-0 flex-1 text-[14px] leading-snug break-words">
                  <span className="font-semibold">{r.app_name}</span>
                  <span className="text-ink-2" aria-hidden="true">
                    {" → "}
                  </span>
                  <span className="sr-only"> plays on </span>
                  {targets.map((t, j) => (
                    <span key={t.id}>
                      {j > 0 && (
                        <span className="text-ink-2">
                          <span aria-hidden="true"> + </span>
                          <span className="sr-only"> and </span>
                        </span>
                      )}
                      <span className={t.offline ? "text-ink-2" : ""} title={t.offline ? `${t.name} (offline)` : t.name}>
                        {t.name}
                        {t.offline && <span className="text-[11px] whitespace-nowrap uppercase"> (offline)</span>}
                      </span>
                    </span>
                  ))}
                  {r.volume !== null && (
                    <span className="vfd ml-2 text-[12px] whitespace-nowrap">
                      <span aria-hidden="true">VOL {String(r.volume).padStart(3, "0")}</span>
                      <span className="sr-only">, volume {r.volume} percent</span>
                    </span>
                  )}
                </p>
                <button
                  type="button"
                  onClick={() => void command({ type: "forget_route", app_id: r.app_id })}
                  className="key px-3"
                  aria-label={`Forget the saved route for ${r.app_name}`}
                >
                  Clear
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}
