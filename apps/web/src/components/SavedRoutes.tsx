// SPDX-License-Identifier: Apache-2.0
import { command } from "../lib/client";
import { routeTargets } from "../lib/routing";
import { useApp } from "../store";
import { ArrowRightIcon, DeviceKindIcon } from "./Icons";

export function SavedRoutes() {
  const routes = useApp((s) => s.routes);
  const devices = useApp((s) => s.devices);

  return (
    <section aria-labelledby="routes-title">
      <SectionTitle id="routes-title" title="Saved routes" count={routes.length} />
      {routes.length === 0 ? (
        <p className="rounded-[var(--radius-card)] border border-dashed border-line-strong px-4 py-5 text-sm text-muted">
          The devices you pick are remembered per app, and used again the next time that app plays.
        </p>
      ) : (
        <ul className="divide-y divide-line overflow-hidden rounded-[var(--radius-card)] border border-line bg-surface shadow-card">
          {routes.map((r) => {
            const targets = routeTargets(r, devices);
            return (
              <li key={r.app_id} className="flex min-h-16 items-center gap-3 py-2 pr-2 pl-4">
                <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-0.5">
                  <span className="max-w-full min-w-0 truncate font-semibold">{r.app_name}</span>
                  <span className="inline-flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm">
                    {targets.map((t, i) => (
                      <span key={t.id} className="inline-flex min-w-0 items-center gap-1.5">
                        {/* The arrow rides with the first device so it never sits alone on a wrapped line. */}
                        {i === 0 && (
                          <>
                            <ArrowRightIcon size={14} className="shrink-0 text-faint" />
                            <span className="sr-only">plays on</span>
                          </>
                        )}
                        {i > 0 && (
                          <>
                            <span className="text-faint" aria-hidden="true">
                              +
                            </span>
                            <span className="sr-only">and</span>
                          </>
                        )}
                        <span
                          className={`inline-flex min-w-0 items-center gap-1.5 ${t.offline ? "text-faint" : "text-muted"}`}
                          title={t.offline ? `${t.name} (offline)` : t.name}
                        >
                          <DeviceKindIcon kind={t.device?.kind ?? "other"} size={14} className="shrink-0" />
                          <span className="min-w-0 break-words">
                            {t.name}
                            {t.offline && <span className="whitespace-nowrap"> (offline)</span>}
                          </span>
                        </span>
                      </span>
                    ))}
                    {r.volume !== null && <span className="shrink-0 text-muted tabular-nums">· {r.volume}%</span>}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => void command({ type: "forget_route", app_id: r.app_id })}
                  className="h-11 shrink-0 rounded-full px-4 text-sm font-semibold text-muted transition hover:bg-surface-2 hover:text-danger active:scale-95"
                  aria-label={`Forget the saved route for ${r.app_name}`}
                >
                  Forget
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

export function SectionTitle({ id, title, count, hint }: { id: string; title: string; count?: number; hint?: string }) {
  return (
    <div className="mb-3 flex items-baseline gap-2 px-1">
      <h2 id={id} className="text-[13px] font-bold tracking-[0.12em] text-muted uppercase">
        {title}
      </h2>
      {count !== undefined && count > 0 && (
        <span className="rounded-full bg-surface-2 px-2 text-xs font-semibold text-muted tabular-nums ring-1 ring-line">
          {count}
        </span>
      )}
      {hint && <span className="ml-auto hidden truncate text-xs text-faint sm:block">{hint}</span>}
    </div>
  );
}
