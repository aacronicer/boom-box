// SPDX-License-Identifier: Apache-2.0
// "Play Spotify on…": pick one or more output devices for an app. Several
// devices play at once, kept in sync by the core.

import type { Device, Stream } from "@boombox/protocol";
import { type ReactNode, type Ref, useEffect, useId, useRef, useState } from "react";

import { command } from "../lib/client";
import { kindLabel, latencyLabel } from "../lib/format";
import {
  type AllState,
  adapterOf,
  allConnectedState,
  initialSelection,
  pickerDevices,
  pickerWarnings,
  primaryLabel,
  showBluetoothAdapters,
  toggleAllConnected,
  toggleOne,
} from "../lib/routing";
import { useApp } from "../store";
import { CheckIcon, CloseIcon, DeviceKindIcon, ResetIcon, SpeakersIcon, WarningIcon } from "./Icons";
import { Sheet } from "./Sheet";

/** The custom box drawn next to a visually hidden native checkbox. */
function Box({ state }: { state: AllState }) {
  const on = state !== "none";
  return (
    <span
      aria-hidden="true"
      className={`grid size-6 shrink-0 place-items-center rounded-lg border-2 transition ${
        on ? "border-accent bg-accent text-accent-ink" : "border-line-strong bg-transparent"
      }`}
    >
      {state === "all" && <CheckIcon size={15} strokeWidth={3} />}
      {state === "some" && <span className="h-0.5 w-2.5 rounded-full bg-current" />}
    </span>
  );
}

interface RowProps {
  label: string;
  detail: string;
  icon: ReactNode;
  state: AllState;
  dim?: boolean;
  onToggle: () => void;
  inputRef?: Ref<HTMLInputElement>;
}

function Row({ label, detail, icon, state, dim = false, onToggle, inputRef }: RowProps) {
  const labelId = useId();
  const detailId = useId();
  const localRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (localRef.current) localRef.current.indeterminate = state === "some";
  }, [state]);

  return (
    <label className="relative flex min-h-16 cursor-pointer items-center gap-3 rounded-2xl px-3 py-2 transition select-none hover:bg-surface-2 active:bg-surface-3 has-[input:focus-visible]:ring-2 has-[input:focus-visible]:ring-accent">
      <input
        ref={(el) => {
          localRef.current = el;
          if (typeof inputRef === "function") inputRef(el);
          else if (inputRef) inputRef.current = el;
        }}
        type="checkbox"
        className="sr-only"
        checked={state === "all"}
        onChange={onToggle}
        aria-labelledby={labelId}
        aria-describedby={detailId}
      />
      <span
        className={`grid size-11 shrink-0 place-items-center rounded-2xl ring-1 ring-line ${
          dim ? "bg-surface-2 text-faint" : "bg-accent-soft text-accent"
        }`}
        aria-hidden="true"
      >
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        {/* Two lines, not one: similar names ("… (HDMI 2)", "… (HDMI 3)") must stay tellable apart on a phone. */}
        <span id={labelId} className={`line-clamp-2 font-semibold leading-snug break-words ${dim ? "text-muted" : ""}`} title={label}>
          {label}
        </span>
        <span id={detailId} className={`block truncate text-xs ${dim ? "text-faint" : "text-muted"}`}>
          {detail}
        </span>
      </span>
      <Box state={state} />
    </label>
  );
}

function deviceDetail(device: Device, playingHere: boolean, showAdapter: boolean): string {
  if (!device.connected) return "Offline — joins when connected";
  const adapter = showAdapter ? adapterOf(device) : null;
  const parts = [adapter ? `${kindLabel(device.kind)} · ${adapter}` : kindLabel(device.kind)];
  const behind = latencyLabel(device.latency_ms);
  if (behind) parts.push(behind);
  if (device.is_default) parts.push("Default");
  if (playingHere) parts.push("Playing now");
  return parts.join(" · ");
}

function PickerSheet({ stream }: { stream: Stream }) {
  const devices = useApp((s) => s.devices);
  const route = useApp((s) => s.routes.find((r) => r.app_id === stream.app_id));
  const close = useApp((s) => s.closePicker);
  // Seeded once per opening; later core updates don't clobber the user's picks.
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => {
    const s = useApp.getState();
    return new Set(initialSelection(stream, s.routes, s.devices));
  });
  const firstRef = useRef<HTMLInputElement>(null);

  const list = pickerDevices(devices);
  const connected = list.filter((d) => d.connected);
  // Only offer devices the UI can show a row for.
  const chosen = list.filter((d) => selected.has(d.id)).map((d) => d.id);
  const count = chosen.length;
  const offlineChosen = list.filter((d) => !d.connected && selected.has(d.id)).length;
  const showAdapter = showBluetoothAdapters(list);
  const warnings = pickerWarnings(list, chosen);

  const play = () => {
    if (count === 0) return;
    close();
    void command({ type: "route", stream_id: stream.id, device_ids: chosen });
  };
  const reset = () => {
    close();
    void command({ type: "unroute", stream_id: stream.id });
  };

  const name = stream.app_name;

  return (
    <Sheet
      onClose={close}
      labelledBy="picker-title"
      describedBy="picker-desc"
      initialFocus={firstRef}
      returnFocus={() => document.querySelector<HTMLElement>(`[data-picker-for="${CSS.escape(stream.id)}"]`)}
      className="flex max-h-[92dvh] max-w-md flex-col sm:max-h-[min(42rem,calc(100dvh-3rem))]"
    >
      <div className="mx-auto mt-2.5 h-1 w-10 shrink-0 rounded-full bg-line-strong sm:hidden" aria-hidden="true" />
      <div className="flex shrink-0 items-start gap-3 px-6 pt-4 pb-3 sm:pt-6">
        <div className="min-w-0 flex-1">
          <h2 id="picker-title" className="truncate text-xl font-bold tracking-tight">
            Play {name} on…
          </h2>
          <p id="picker-desc" className="mt-1 text-sm text-muted">
            Pick one or more. Boom Box remembers this for {name}.
          </p>
        </div>
        <button
          type="button"
          onClick={close}
          className="-mt-2 -mr-2 grid size-11 shrink-0 place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-text"
          aria-label="Close"
        >
          <CloseIcon size={18} />
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 pb-2">
        {list.length === 0 ? (
          <p className="px-3 py-6 text-center text-sm text-muted">No output devices yet.</p>
        ) : (
          <fieldset className="flex min-w-0 flex-col gap-0.5">
            <legend className="sr-only">Devices for {name}</legend>
            {connected.length >= 2 && (
              <>
                <Row
                  inputRef={firstRef}
                  label="All devices"
                  detail={`All ${connected.length} connected, in sync`}
                  icon={<SpeakersIcon size={20} />}
                  state={allConnectedState(selected, list)}
                  onToggle={() => setSelected((s) => toggleAllConnected(s, list))}
                />
                <div className="mx-3 my-1 border-t border-line" aria-hidden="true" />
              </>
            )}
            {list.map((d, i) => (
              <Row
                key={d.id}
                inputRef={i === 0 && connected.length < 2 ? firstRef : undefined}
                label={d.name}
                detail={deviceDetail(d, stream.device_ids.includes(d.id), showAdapter)}
                icon={<DeviceKindIcon kind={d.kind} size={20} />}
                state={selected.has(d.id) ? "all" : "none"}
                dim={!d.connected}
                onToggle={() => setSelected((s) => toggleOne(s, d.id))}
              />
            ))}
          </fieldset>
        )}
      </div>

      <div className="shrink-0 border-t border-line px-6 pt-3 pb-[calc(1rem+env(safe-area-inset-bottom))] sm:pb-5">
        {/* One polite live region: hints and warnings are read out as picks change. */}
        <div aria-live="polite" className="flex flex-col gap-1.5">
          {warnings.length > 0 && (
            <ul className="flex flex-col gap-1.5" aria-label="Heads-up">
              {warnings.map((w) => (
                <li key={w.key} className="flex items-start gap-2 rounded-xl bg-surface-2 px-3 py-2 text-xs text-muted ring-1 ring-line">
                  <WarningIcon size={14} className="mt-px shrink-0 text-warn" />
                  <span className="min-w-0 break-words">{w.text}</span>
                </li>
              ))}
            </ul>
          )}
          {/* With warnings showing, the general hint gives way so the list keeps its room on a phone. */}
          {warnings.length === 0 && (
            <p className="min-h-5 text-center text-xs text-muted">
              {count >= 2
                ? "Plays on all of them at once, kept in sync. Bluetooth adds a short delay."
                : offlineChosen > 0
                  ? "Starts when the device connects."
                  : ""}
            </p>
          )}
        </div>
        <button
          type="button"
          onClick={play}
          disabled={count === 0}
          className="mt-2 h-12 w-full rounded-full bg-accent font-semibold text-accent-ink transition hover:bg-accent-strong active:scale-[0.98] disabled:bg-surface-3 disabled:text-faint disabled:active:scale-100"
        >
          {primaryLabel(count)}
        </button>
        <div className="mt-2 flex items-center gap-2">
          {route && (
            <button
              type="button"
              onClick={reset}
              className="inline-flex h-11 items-center gap-2 rounded-full px-4 text-sm font-semibold text-muted transition hover:bg-surface-2 hover:text-text active:scale-95"
            >
              <ResetIcon size={16} />
              Reset to default
            </button>
          )}
          <button
            type="button"
            onClick={close}
            className="ml-auto h-11 rounded-full px-5 text-sm font-semibold text-muted transition hover:bg-surface-2 hover:text-text active:scale-95"
          >
            Cancel
          </button>
        </div>
      </div>
    </Sheet>
  );
}

/** Mounted once; shows the picker for whichever stream asked for it. */
export function DevicePicker() {
  const stream = useApp((s) => s.streams.find((x) => x.id === s.pickerStreamId));
  if (!stream) return null;
  return <PickerSheet key={stream.id} stream={stream} />;
}
