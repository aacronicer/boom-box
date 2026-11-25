// SPDX-License-Identifier: Apache-2.0
// An output: one device, a row in the speaker selector. When the console is
// wide enough, name, volume slot and fallback key share one line.

import type { Device, Stream } from "@boombox/protocol";
import { useDroppable } from "@dnd-kit/core";
import { memo } from "react";
import { useShallow } from "zustand/react/shallow";

import { command } from "../lib/client";
import { deviceMeta, streamTitle } from "../lib/format";
import { adapterOf, alsoOn, alsoOnLabel, showBluetoothAdapters } from "../lib/routing";
import { useApp } from "../store";
import { DeviceKindIcon } from "./Icons";
import { VolumePlate } from "./VolumeSlider";

export const deviceDropId = (id: string) => `device:${id}`;

function PlayingHere({ streams, device }: { streams: Stream[]; device: Device }) {
  const devices = useApp((s) => s.devices);
  if (streams.length === 0) {
    return <p className="text-[13px] text-ink-2">Nothing playing here</p>;
  }
  return (
    <ul className="flex min-w-0 flex-col gap-1" aria-label="Playing here">
      {streams.map((s) => {
        const others = alsoOn(s, device.id, devices);
        const also = alsoOnLabel(others);
        const title = streamTitle(s);
        return (
          <li key={s.id} className="flex min-w-0 items-baseline gap-2 text-[13px]">
            <span className="min-w-0 truncate">
              <span className="font-medium">{s.app_name}</span>
              {title !== s.app_name && <span className="text-ink-2"> · {title}</span>}
            </span>
            {also && (
              <span
                className="vfd max-w-[45%] shrink-0 truncate text-[11px] uppercase"
                title={`Also playing on ${others.join(", ")}, in sync`}
              >
                {also}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

interface Props {
  device: Device;
  /** A drag is in progress somewhere on the page. */
  dragging: boolean;
}

/** A tiny speaker grille with the device's kind in the middle. */
function GrilleBadge({ device }: { device: Device }) {
  const offline = !device.connected;
  return (
    <span className="chrome grid size-11 shrink-0 place-items-center rounded-full p-[3px] shadow-[0_2px_4px_rgba(0,0,0,0.5)]" aria-hidden="true">
      <span className="grille grid size-full place-items-center rounded-full">
        <DeviceKindIcon kind={device.kind} size={17} className={offline ? "text-ink-2" : "text-vfd"} />
      </span>
    </span>
  );
}

export const DeviceCard = memo(function DeviceCard({ device, dragging }: Props) {
  const streams = useApp(useShallow((s) => s.streams.filter((x) => x.device_ids.includes(device.id))));
  const isFallback = useApp((s) => s.fallbackDeviceId === device.id);
  const showAdapter = useApp((s) => showBluetoothAdapters(s.devices));
  const { setNodeRef, isOver } = useDroppable({ id: deviceDropId(device.id), data: { deviceId: device.id } });

  const offline = !device.connected;
  const adapter = showAdapter ? adapterOf(device) : null;

  return (
    <article
      ref={setNodeRef}
      aria-label={`${device.name}${offline ? ", offline" : ""}`}
      className={`relative min-w-0 rounded-[10px] py-4 transition-[outline-color] ${
        isOver ? "outline-2 outline-offset-2 outline-accent" : "outline-transparent"
      }`}
    >
      <div className="@container">
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2.5 @2xl:grid-cols-[minmax(0,15rem)_minmax(0,1fr)_auto]">
          <div className="flex min-w-0 items-center gap-3">
            <GrilleBadge device={device} />
            <div className="min-w-0 flex-1">
              <h3 className="flex min-w-0 items-center gap-2 text-[15px] leading-tight font-semibold">
                <span className={`lamp ${offline ? "lamp-off" : "lamp-on"}`} aria-hidden="true" />
                <span className={`line-clamp-2 break-words ${offline ? "text-ink-2" : ""}`}>{device.name}</span>
              </h3>
              <p className="vfd mt-1.5 text-[12px] leading-snug">
                <span className="sr-only">{offline ? "" : "Connected, "}</span>
                {deviceMeta(device, adapter)}
                {device.is_default && device.connected && <span className="whitespace-nowrap" title="The system's default output"> · DEFAULT</span>}
              </p>
            </div>
          </div>

          <div className="col-span-2 row-start-2 flex min-w-0 @2xl:col-span-1 @2xl:col-start-2 @2xl:row-start-1">
            <VolumePlate
              value={device.volume}
              muted={device.muted}
              disabled={offline}
              label={`${device.name} volume`}
              onChange={(level) => void command({ type: "set_volume", target: { device: device.id }, level })}
            />
          </div>

          <button
            type="button"
            aria-pressed={isFallback}
            aria-label={isFallback ? `Stop using ${device.name} as fallback` : `Use ${device.name} as fallback`}
            title={
              isFallback
                ? "Fallback: an app lands here when all of its speakers disconnect"
                : "Make this the fallback speaker"
            }
            onClick={() => void command({ type: "set_fallback", device_id: isFallback ? null : device.id })}
            className="key col-start-2 row-start-1 px-2.5 text-[12px] @2xl:col-start-3"
          >
            <span className={`lamp ${isFallback ? "lamp-vfd" : ""}`} aria-hidden="true" />
            Fallback
          </button>
        </div>

        <div className="mt-2.5 flex min-w-0 items-baseline gap-2.5 px-1 @2xl:pl-14">
          <span className="legend shrink-0 text-[11px] text-ink-2" aria-hidden="true">
            From
          </span>
          <div className="min-w-0 flex-1">
            <PlayingHere streams={streams} device={device} />
          </div>
        </div>
      </div>

      {dragging && (
        <span
          className={`legend pointer-events-none absolute top-2 right-0 rounded-[4px] px-2 py-1.5 text-[11px] ${
            isOver ? "bg-accent text-black" : "vfd-glass text-vfd"
          }`}
          aria-hidden="true"
        >
          {offline ? "Play only here, once connected" : "Play only here"}
        </span>
      )}
    </article>
  );
});
