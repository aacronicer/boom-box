// SPDX-License-Identifier: Apache-2.0
import type { Device, Stream } from "@boombox/protocol";
import { useDroppable } from "@dnd-kit/core";
import { memo } from "react";
import { useShallow } from "zustand/react/shallow";

import { command } from "../lib/client";
import { streamTitle } from "../lib/format";
import { useApp } from "../store";
import { ArrowRightIcon, DeviceKindIcon, KIND_LABEL, StarIcon } from "./Icons";
import { Artwork } from "./StreamCard";
import { VolumeSlider } from "./VolumeSlider";

export const deviceDropId = (id: string) => `device:${id}`;

function PlayingHere({ streams }: { streams: Stream[] }) {
  if (streams.length === 0) {
    return <p className="text-sm text-faint">Nothing playing here</p>;
  }
  return (
    <ul className="flex flex-col gap-2" aria-label="Playing here">
      {streams.map((s) => (
        <li key={s.id} className="flex min-w-0 items-center gap-2.5">
          <Artwork stream={s} size={28} />
          <span className="min-w-0 truncate text-sm">
            <span className="font-medium">{s.app_name}</span>
            {streamTitle(s) !== s.app_name && <span className="text-muted"> · {streamTitle(s)}</span>}
          </span>
        </li>
      ))}
    </ul>
  );
}

interface Props {
  device: Device;
  /** A drag is in progress somewhere on the page. */
  dragging: boolean;
}

export const DeviceCard = memo(function DeviceCard({ device, dragging }: Props) {
  const streams = useApp(useShallow((s) => s.streams.filter((x) => x.device_id === device.id)));
  const isFallback = useApp((s) => s.fallbackDeviceId === device.id);
  const moving = useApp((s) => s.streams.find((x) => x.id === s.movingStreamId));
  const cancelMove = useApp((s) => s.cancelMove);
  const { setNodeRef, isOver } = useDroppable({ id: deviceDropId(device.id), data: { deviceId: device.id } });

  const offline = !device.connected;
  const target = dragging || !!moving;
  const alreadyHere = moving?.device_id === device.id;

  const sendHere = async () => {
    if (!moving) return;
    cancelMove();
    await command({ type: "route", stream_id: moving.id, device_id: device.id });
  };

  return (
    <article
      ref={setNodeRef}
      aria-label={`${device.name}${offline ? ", offline" : ""}`}
      className={`relative rounded-[var(--radius-card)] border bg-surface p-4 shadow-card transition-[border-color,box-shadow,transform,background-color] duration-200 ${
        isOver
          ? "scale-[1.015] border-accent bg-accent-soft ring-4 ring-accent-soft"
          : target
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
          <h3 className="truncate text-[17px] leading-snug font-semibold">{device.name}</h3>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
            <span className="inline-flex items-center gap-1.5">
              <span
                className={`size-1.5 rounded-full ${offline ? "bg-faint" : "bg-ok"}`}
                aria-hidden="true"
              />
              {offline ? "Offline" : "Connected"}
            </span>
            <span aria-hidden="true">·</span>
            <span>{KIND_LABEL[device.kind]}</span>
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
          title={isFallback ? "Fallback device: streams land here when their device drops" : "Make this the fallback device"}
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
        <PlayingHere streams={streams} />
      </div>

      {isOver && (
        <div className="pointer-events-none absolute inset-x-0 -bottom-3 flex justify-center">
          <span className="rounded-full bg-accent px-3 py-1 text-xs font-semibold text-accent-ink shadow-lift">
            {offline ? "Save for when it connects" : "Release to send here"}
          </span>
        </div>
      )}

      {moving && (
        <button
          type="button"
          onClick={() => void sendHere()}
          className="animate-fade absolute inset-0 flex items-end justify-end rounded-[var(--radius-card)] bg-bg/15 p-3 transition hover:bg-accent-soft focus-visible:bg-accent-soft"
          aria-label={`Send ${moving.app_name} to ${device.name}${offline ? " when it connects" : ""}`}
        >
          <span className="inline-flex h-11 items-center gap-2 rounded-full bg-accent px-5 text-sm font-semibold text-accent-ink shadow-lift">
            {alreadyHere ? "Keep it here" : offline ? "Send when it connects" : "Send here"}
            <ArrowRightIcon size={16} />
          </span>
        </button>
      )}
    </article>
  );
});
