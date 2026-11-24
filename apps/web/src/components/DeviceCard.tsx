// SPDX-License-Identifier: Apache-2.0
// An output: one device. Laid out as a row on the rack, not a card.

import type { Device, Stream } from "@boombox/protocol";
import { useDroppable } from "@dnd-kit/core";
import { memo } from "react";
import { useShallow } from "zustand/react/shallow";

import { command } from "../lib/client";
import { deviceMeta, streamTitle } from "../lib/format";
import { adapterOf, alsoOn, alsoOnLabel, showBluetoothAdapters } from "../lib/routing";
import { useApp } from "../store";
import { DeviceKindIcon } from "./Icons";
import { VolumeSlider } from "./VolumeSlider";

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
                className="readout shrink-0 truncate text-[11px] text-ink-2 uppercase max-w-[45%]"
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
      className={`relative min-w-0 py-4 transition-[background-color,box-shadow] ${
        isOver ? "bg-raised shadow-[inset_2px_0_0_var(--amber)]" : ""
      }`}
    >
      <div className="flex min-w-0 items-start gap-3">
        <span className={`led mt-[6px] ${offline ? "led-red" : "led-green"}`} aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <h3 className={`line-clamp-2 text-[15px] leading-tight font-semibold break-words ${offline ? "text-ink-2" : ""}`}>
            {device.name}
          </h3>
          <p className="readout mt-1.5 flex min-w-0 items-center gap-2 text-[12px] text-ink-2">
            <DeviceKindIcon kind={device.kind} size={14} className="shrink-0" />
            <span className="truncate">
              <span className="sr-only">{offline ? "" : "Connected, "}</span>
              {deviceMeta(device, adapter)}
              {device.is_default && device.connected && <span title="The system's default output"> · DEFAULT</span>}
            </span>
          </p>
        </div>
        <button
          type="button"
          aria-pressed={isFallback}
          aria-label={isFallback ? `Stop using ${device.name} as fallback` : `Use ${device.name} as fallback`}
          title={
            isFallback
              ? "Fallback: an app lands here when all of its outputs disconnect"
              : "Make this the fallback output"
          }
          onClick={() => void command({ type: "set_fallback", device_id: isFallback ? null : device.id })}
          className={`btn btn-quiet -mt-2.5 -mr-2 px-2 text-[12px] ${isFallback ? "!text-ink" : ""}`}
        >
          <span className={`led ${isFallback ? "led-amber" : ""}`} aria-hidden="true" />
          Fallback
        </button>
      </div>

      <div className="mt-1.5 flex min-w-0">
        <VolumeSlider
          value={device.volume}
          muted={device.muted}
          disabled={offline}
          label={`${device.name} volume`}
          onChange={(level) => void command({ type: "set_volume", target: { device: device.id }, level })}
        />
      </div>

      <div className="flex min-w-0 items-baseline gap-2.5">
        <span className="legend shrink-0 text-[12px] text-ink-2" aria-hidden="true">
          From
        </span>
        <div className="min-w-0 flex-1">
          <PlayingHere streams={streams} device={device} />
        </div>
      </div>

      {dragging && (
        <span
          className={`legend pointer-events-none absolute top-3 right-0 border px-2 py-1.5 text-[12px] ${
            isOver ? "border-amber bg-amber text-amber-ink" : "border-rule-strong bg-panel text-ink-2"
          }`}
          aria-hidden="true"
        >
          {offline ? "Play only here, once connected" : "Play only here"}
        </span>
      )}
    </article>
  );
});
