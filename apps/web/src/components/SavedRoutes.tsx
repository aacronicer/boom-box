// SPDX-License-Identifier: Apache-2.0
import { command } from "../lib/client";
import { routeTargets } from "../lib/routing";
import { useApp } from "../store";

export function SavedRoutes() {
  const routes = useApp((s) => s.routes);
  const devices = useApp((s) => s.devices);

  return (
    <section aria-labelledby="routes-title">
      <SectionTitle id="routes-title" title="Saved routes" />
      {routes.length === 0 ? (
        <p className="py-4 text-[13px] text-ink-2">
          The devices you pick are remembered per app, and used again the next time that app plays.
        </p>
      ) : (
        <ul className="divide-y divide-rule">
          {routes.map((r) => {
            const targets = routeTargets(r, devices);
            return (
              <li key={r.app_id} className="flex min-h-14 items-center gap-3 py-2">
                <p className="min-w-0 flex-1 text-[14px] leading-snug break-words">
                  <span className="font-semibold">{r.app_name}</span>
                  <span className="text-ink-2" aria-hidden="true">
                    {" → "}
                  </span>
                  <span className="sr-only"> plays on </span>
                  {targets.map((t, i) => (
                    <span key={t.id}>
                      {i > 0 && (
                        <span className="text-ink-2">
                          <span aria-hidden="true"> + </span>
                          <span className="sr-only"> and </span>
                        </span>
                      )}
                      <span className={t.offline ? "text-ink-2" : ""} title={t.offline ? `${t.name} (offline)` : t.name}>
                        {t.name}
                        {t.offline && <span className="readout text-[11px] whitespace-nowrap uppercase"> (offline)</span>}
                      </span>
                    </span>
                  ))}
                  {r.volume !== null && (
                    <span className="readout ml-2 text-[12px] whitespace-nowrap text-ink-2">
                      <span aria-hidden="true">VOL {String(r.volume).padStart(3, "0")}</span>
                      <span className="sr-only">, volume {r.volume} percent</span>
                    </span>
                  )}
                </p>
                <button
                  type="button"
                  onClick={() => void command({ type: "forget_route", app_id: r.app_id })}
                  className="btn btn-quiet"
                  aria-label={`Forget the saved route for ${r.app_name}`}
                >
                  Clear
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/** A faceplate legend sitting on a hairline that runs to the edge. */
export function SectionTitle({ id, title, hint }: { id: string; title: string; hint?: string }) {
  return (
    <div className="flex min-h-10 min-w-0 items-center gap-3">
      <h2 id={id} className="legend shrink-0 text-ink-2">
        {title}
      </h2>
      <span className="h-px min-w-6 flex-1 bg-rule" aria-hidden="true" />
      {hint && <span className="hidden shrink-0 text-[12px] text-ink-2 sm:block">{hint}</span>}
    </div>
  );
}
