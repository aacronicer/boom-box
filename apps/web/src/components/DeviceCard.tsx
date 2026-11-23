// SPDX-License-Identifier: Apache-2.0
import type { Device, Stream } from "@boombox/protocol";
import { useDroppable } from "@dnd-kit/core";
import { type ReactNode, memo } from "react";
import { useShallow } from "zustand/react/shallow";

import { command } from "../lib/client";
import { kindLabel, latencyLabel, streamTitle } from "../lib/format";
import { adapterOf, alsoOn, alsoOnLabel, showBluetoothAdapters } from "../lib/routing";
import { useApp } from "../store";
import { DeviceKindIcon, SpeakersIcon, StarIcon } from "./Icons";
import { Artwork } from "./StreamCard";
import { VolumeSlider } from "./VolumeSlider";

export const deviceDropId = (id: string) => `device:${id}`;

function PlayingHere({ streams, device }: { streams: Stream[]; device: Device }) {
  const devices = useApp((s) => s.devices);
  if (streams.length === 0) {
    return <p className="text-sm text-faint">Nothing playing here</p>;
  }
  return (
    <ul className="flex flex-col gap-2" aria-label="Playing here">
      {streams.map((s) => {
        const others = alsoOn(s, device.id, devices);
        const also = alsoOnLabel(others);
        return (
          <li key={s.id} className="flex min-w-0 items-center gap-2.5">
            <Artwork stream={s} size={28} />
            <span className="min-w-0 flex-1 truncate text-sm">
              <span className="font-medium">{s.app_name}</span>
              {streamTitle(s) !== s.app_name && <span className="text-muted"> · {streamTitle(s)}</span>}
            </span>
            {also && (
              <span
                className="inline-flex max-w-[45%] shrink-0 items-center gap-1 rounded-full bg-surface-2 px-2 py-0.5 text-xs font-medium text-muted ring-1 ring-line"
                title={`Also playing on ${others.join(", ")}, in sync`}
              >
                <SpeakersIcon size={12} className="shrink-0" />
                <span className="truncate">{also}</span>
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * One part of the subtitle, led by a "·". The row is clipped by exactly one
 * separator's width, so whichever part starts a line has its "·" hidden: a
 * narrow card wraps cleanly, with no dot hanging at either end of a line, and
 * each part is short enough never to overflow the column.
 */
function Detail({ children, title }: { children: ReactNode; title?: string }) {
  return (
    <span className="inline-flex items-center whitespace-nowrap" title={title}>
      <span aria-hidden="true" className="w-5 shrink-0 text-center">
        ·
      </span>
      {children}
    </span>
  );
}

interface Props {
  device: Device;
  /** A drag is in progress somewhere on the page. */
  dragging: boolean;
}

export const DeviceCard = memo(function DeviceCard({ device, dragging }: Props) {
  const streams = useApp(useShallow((s) => s.streams.filter((x) => x.device_ids.includes(device.id))));
  const isFallback = useApp((s) => s.fallbackDeviceId === device.id);
  const showAdapter = useApp((s) => showBluetoothAdapters(s.devices));
  const { setNodeRef, isOver } = useDroppable({ id: deviceDropId(device.id), data: { deviceId: device.id } });

  const offline = !device.connected;
  const adapter = showAdapter ? adapterOf(device) : null;
  const behind = latencyLabel(device.latency_ms);

  return (
    <article
      ref={setNodeRef}
      aria-label={`${device.name}${offline ? ", offline" : ""}`}
      className={`relative min-w-0 rounded-[var(--radius-card)] border bg-surface p-4 shadow-card transition-[border-color,box-shadow,transform,background-color] duration-200 ${
        isOver
          ? "scale-[1.015] border-accent bg-accent-soft ring-4 ring-accent-soft"
          : dragging
            ? "border-dashed border-accent/50"
            : "border-line"
      }`}
    >
      <div className={`flex items-start gap-3 ${offline ? "opacity-55" : ""}`}>
        <div
          className={`grid size-12 shrink-0 place-items-center rounded-2xl ring-1 ring-line ${
            offline ? "bg-surface-2 text-faint" : "bg-accent-soft text-accent"
          }`}
        >
          <DeviceKindIcon kind={device.kind} size={22} />
        </div>
        <div className="min-w-0 flex-1 pt-0.5">
          <h3 className="line-clamp-2 text-[17px] leading-snug font-semibold break-words">{device.name}</h3>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
            <span className="min-w-0 overflow-hidden">
              <span className="-ml-5 flex flex-wrap items-center gap-y-1">
                <Detail>
                  <span className="inline-flex items-center gap-1.5">
                    <span
                      className={`size-1.5 rounded-full ${offline ? "bg-faint" : "bg-ok"}`}
                      aria-hidden="true"
                    />
                    {offline ? "Offline" : "Connected"}
                  </span>
                </Detail>
                <Detail>{kindLabel(device.kind)}</Detail>
                {adapter && <Detail title="The Bluetooth adapter this device uses">{adapter}</Detail>}
                {behind && (
                  <Detail title="How far behind this device plays. Devices playing in a group wait for the slowest one.">
                    {behind}
                  </Detail>
                )}
              </span>
            </span>
            {device.is_default && (
              <span className="rounded-full bg-surface-2 px-2 py-0.5 font-semibold text-text ring-1 ring-line">
                Default
              </span>
            )}
            {isFallback && (
              <span className="rounded-full bg-accent-soft px-2 py-0.5 font-semibold text-accent">Fallback</span>
            )}
          </div>
        </div>
        <button
          type="button"
          aria-pressed={isFallback}
          aria-label={isFallback ? `Stop using ${device.name} as fallback` : `Use ${device.name} as fallback`}
          title={isFallback ? "Fallback device: an app lands here when all of its devices disconnect" : "Make this the fallback device"}
          onClick={() => void command({ type: "set_fallback", device_id: isFallback ? null : device.id })}
          className={`-mt-1 -mr-1 grid size-11 shrink-0 place-items-center rounded-full transition hover:bg-surface-2 active:scale-90 ${
            isFallback ? "text-accent" : "text-faint hover:text-text"
          }`}
        >
          <StarIcon filled={isFallback} size={20} />
        </button>
      </div>

      <div className="mt-2">
        <VolumeSlider
          value={device.volume}
          muted={device.muted}
          disabled={offline}
          label={`${device.name} volume`}
          onChange={(level) => void command({ type: "set_volume", target: { device: device.id }, level })}
        />
      </div>

      <div className="mt-1 border-t border-line pt-3">
        <PlayingHere streams={streams} device={device} />
      </div>

      {dragging && (
        <div className="pointer-events-none absolute inset-x-0 -bottom-3 flex justify-center" aria-hidden="true">
          <span
            className={`rounded-full px-3 py-1 text-xs font-semibold shadow-lift transition-colors ${
              isOver ? "bg-accent text-accent-ink" : "bg-surface-3 text-muted ring-1 ring-line"
            }`}
          >
            {offline ? "Play only here, once it connects" : "Play only here"}
          </span>
        </div>
      )}
    </article>
  );
});
