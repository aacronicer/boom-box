// SPDX-License-Identifier: Apache-2.0
import { command } from "../lib/client";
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
          Every move you make is remembered per app, and replayed the next time that app plays.
        </p>
      ) : (
        <ul className="divide-y divide-line overflow-hidden rounded-[var(--radius-card)] border border-line bg-surface shadow-card">
          {routes.map((r) => {
            const device = devices.find((d) => d.id === r.device_id);
            const offline = !device?.connected;
            return (
              <li key={r.app_id} className="flex min-h-16 items-center gap-3 py-2 pr-2 pl-4">
                <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-0.5">
                  <span className="truncate font-semibold">{r.app_name}</span>
                  <ArrowRightIcon size={14} className="shrink-0 text-faint" />
                  <span className={`inline-flex min-w-0 items-center gap-1.5 text-sm ${offline ? "text-faint" : "text-muted"}`}>
                    <DeviceKindIcon kind={device?.kind ?? "other"} size={14} className="shrink-0" />
                    <span className="truncate">{device?.name ?? r.device_id}</span>
                    {offline && <span className="shrink-0">(offline)</span>}
                    {r.volume !== null && <span className="shrink-0 tabular-nums">· {r.volume}%</span>}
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
