// SPDX-License-Identifier: Apache-2.0
// "Play Spotify on…": pick one or more output devices for an app. Several
// devices play at once, kept in sync by the core.

import type { Device, Stream } from "@boombox/protocol";
import { type ReactNode, type Ref, useEffect, useId, useRef, useState } from "react";

import { command } from "../lib/client";
import { kindLabel, latencyLabel, streamTitle } from "../lib/format";
import {
  siblingCount,
  streamNoun,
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
import { CheckIcon, CloseIcon, DeviceKindIcon, ResetIcon, SpeakersIcon } from "./Icons";
import { Sheet } from "./Sheet";

/** The square lamp key drawn next to a visually hidden native checkbox. */
function Key({ state }: { state: AllState }) {
  const on = state !== "none";
  return (
    <span
      aria-hidden="true"
      className={`grid size-5 shrink-0 place-items-center rounded-[2px] border transition-colors ${
        on ? "border-black bg-vfd text-black shadow-[0_0_8px_var(--vfd)]" : "border-black bg-[#050506] shadow-[inset_0_1px_2px_rgba(0,0,0,0.9)]"
      }`}
    >
      {state === "all" && <CheckIcon size={13} strokeWidth={3} />}
      {state === "some" && <span className="h-0.5 w-2.5 bg-current" />}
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
    <label className="relative flex min-h-14 cursor-pointer items-center gap-3 px-5 py-2 transition-colors select-none hover:bg-panel-2 active:bg-black/40 has-[input:focus-visible]:outline-2 has-[input:focus-visible]:-outline-offset-2 has-[input:focus-visible]:outline-accent">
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
      <Key state={state} />
      <span className="grid size-6 shrink-0 place-items-center text-ink-2" aria-hidden="true">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        {/* Two lines, not one: similar names ("… (HDMI 2)", "… (HDMI 3)") must stay tellable apart on a phone. */}
        <span id={labelId} className={`line-clamp-2 text-[15px] leading-snug font-semibold break-words ${dim ? "text-ink-2" : ""}`} title={label}>
          {label}
        </span>
        <span id={detailId} className="mt-0.5 block truncate font-mono text-[11px] text-ink-2 uppercase">
          {detail}
        </span>
      </span>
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
  // Several streams of this app (browser tabs): route just this one, or all.
  const siblings = useApp((s) => siblingCount(s.streams, stream));
  const noun = streamNoun(stream.app_id);
  const [alone, setAlone] = useState(siblings > 1);

  const list = pickerDevices(devices, route?.device_ids);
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
    void command({ type: "route", stream_id: stream.id, device_ids: chosen, only_stream: siblings > 1 && alone });
  };
  const reset = () => {
    close();
    void command({ type: "unroute", stream_id: stream.id });
  };

  const name = stream.app_name;
  const onlyThis = siblings > 1 && alone;
  const what = onlyThis ? `this ${noun}` : name;

  return (
    <Sheet
      onClose={close}
      labelledBy="picker-title"
      describedBy="picker-desc"
      initialFocus={firstRef}
      returnFocus={() => document.querySelector<HTMLElement>(`[data-picker-for="${CSS.escape(stream.id)}"]`)}
      className="flex max-h-[92dvh] max-w-md flex-col sm:max-h-[min(42rem,calc(100dvh-3rem))]"
    >
      <div className="flex shrink-0 items-start gap-3 border-b border-rule py-3 pr-3 pl-5">
        <div className="min-w-0 flex-1 pt-1">
          <p className="legend text-[12px] text-ink-2" aria-hidden="true">
            Speaker selector
          </p>
          <h2 id="picker-title" className="mt-1.5 truncate text-[17px] leading-tight font-semibold">
            Play {onlyThis ? streamTitle(stream) : name} on…
          </h2>
          <p id="picker-desc" className="mt-1 text-[13px] text-ink-2">
            {onlyThis
              ? `Pick one or more. Only ${what} moves, until it closes; ${name}'s other ${noun}s stay where they are.`
              : `Pick one or more. Boom Box remembers this for ${name}.`}
          </p>
        </div>
        <button type="button" onClick={close} className="key key-square key-ghost" aria-label="Close">
          <CloseIcon size={18} />
        </button>
      </div>

      {siblings > 1 && (
        <div className="shrink-0 border-b border-rule px-5 py-3">
          <p className="legend mb-2 text-[11px] text-ink-2" aria-hidden="true">
            {name} has {siblings} {noun}s playing
          </p>
          <div className="grid grid-cols-2 gap-2" role="group" aria-label={`Which ${noun}s to move`}>
            <button type="button" className="key" aria-pressed={alone} onClick={() => setAlone(true)}>
              <span className={`lamp ${alone ? "lamp-vfd" : ""}`} aria-hidden="true" />
              Only this {noun}
            </button>
            <button type="button" className="key" aria-pressed={!alone} onClick={() => setAlone(false)}>
              <span className={`lamp ${!alone ? "lamp-vfd" : ""}`} aria-hidden="true" />
              All {siblings} {noun}s
            </button>
          </div>
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {list.length === 0 ? (
          <p className="px-5 py-6 text-[13px] text-ink-2">No outputs yet.</p>
        ) : (
          <fieldset className="flex min-w-0 flex-col divide-y divide-rule">
            <legend className="sr-only">Devices for {name}</legend>
            {connected.length >= 2 && (
              <>
                <Row
                  inputRef={firstRef}
                  label="All devices"
                  detail={`All ${connected.length} connected, in sync`}
                  icon={<SpeakersIcon size={18} />}
                  state={allConnectedState(selected, list)}
                  onToggle={() => setSelected((s) => toggleAllConnected(s, list))}
                />
              </>
            )}
            {list.map((d, i) => (
              <Row
                key={d.id}
                inputRef={i === 0 && connected.length < 2 ? firstRef : undefined}
                label={d.name}
                detail={deviceDetail(d, stream.device_ids.includes(d.id), showAdapter)}
                icon={<DeviceKindIcon kind={d.kind} size={18} />}
                state={selected.has(d.id) ? "all" : "none"}
                dim={!d.connected}
                onToggle={() => setSelected((s) => toggleOne(s, d.id))}
              />
            ))}
          </fieldset>
        )}
      </div>

      <div className="shrink-0 border-t border-rule px-5 pt-3 pb-[calc(1rem+env(safe-area-inset-bottom))] sm:pb-4">
        {/* One polite live region: hints and warnings are read out as picks change. */}
        <div aria-live="polite" className="flex flex-col gap-1.5">
          {warnings.length > 0 && (
            <ul className="flex flex-col gap-1.5" aria-label="Heads-up">
              {warnings.map((w) => (
                <li key={w.key} className="flex items-start gap-2.5 border-l-2 border-vfd bg-[#050506] px-3 py-2 text-[13px] leading-snug">
                  <span className="lamp lamp-vfd mt-[5px]" aria-hidden="true" />
                  <span className="min-w-0 break-words">{w.text}</span>
                </li>
              ))}
            </ul>
          )}
          {/* With warnings showing, the general hint gives way so the list keeps its room on a phone. */}
          {warnings.length === 0 && (
            <p className="min-h-5 text-[13px] text-ink-2">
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
          className="key key-main mt-2 h-12 w-full text-[15px]"
        >
          {primaryLabel(count)}
        </button>
        <div className="mt-2 flex items-center gap-2">
          {stream.pinned ? (
            <button type="button" onClick={reset} className="key key-ghost -ml-3.5">
              <ResetIcon size={16} />
              Follow {name} again
            </button>
          ) : (
            route && (
              <button type="button" onClick={reset} className="key key-ghost -ml-3.5">
                <ResetIcon size={16} />
                Reset to default
              </button>
            )
          )}
          <button type="button" onClick={close} className="key key-ghost -mr-3.5 ml-auto">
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
