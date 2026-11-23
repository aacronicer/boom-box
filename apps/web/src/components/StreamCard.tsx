// SPDX-License-Identifier: Apache-2.0
import type { Device, MediaAction, Stream } from "@boombox/protocol";
import { useDraggable } from "@dnd-kit/core";
import { memo, useState } from "react";

import { command } from "../lib/client";
import { appHue, initials, safeArtwork, streamSubtitle, streamTitle } from "../lib/format";
import { useApp } from "../store";
import {
  DeviceKindIcon,
  GripIcon,
  MoveIcon,
  NextIcon,
  PauseIcon,
  PlayIcon,
  PrevIcon,
  ResetIcon,
} from "./Icons";
import { VolumeSlider } from "./VolumeSlider";

export const streamDragId = (id: string) => `stream:${id}`;

export function Artwork({ stream, size = 56 }: { stream: Stream; size?: number }) {
  const url = safeArtwork(stream.media?.artwork_url);
  const [failed, setFailed] = useState<string | null>(null);
  const hue = appHue(stream.app_id);
  const style = { width: size, height: size };

  if (url && failed !== url) {
    return (
      <img
        src={url}
        alt=""
        width={size}
        height={size}
        draggable={false}
        onError={() => setFailed(url)}
        className="shrink-0 rounded-2xl object-cover shadow-card ring-1 ring-line"
        style={style}
      />
    );
  }
  return (
    <div
      aria-hidden="true"
      className="grid shrink-0 place-items-center rounded-2xl text-base font-extrabold tracking-tight text-white ring-1 ring-line"
      style={{
        ...style,
        background: `linear-gradient(140deg, hsl(${hue} 70% 58%), hsl(${(hue + 40) % 360} 62% 38%))`,
        fontSize: size * 0.32,
      }}
    >
      {initials(stream.app_name)}
    </div>
  );
}

function Equalizer({ playing }: { playing: boolean }) {
  return (
    <span className={`eq text-accent ${playing ? "" : "is-paused"}`} aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

function MediaControls({ stream }: { stream: Stream }) {
  const media = stream.media;
  if (!media) return null;
  const playing = media.state === "playing";
  const canToggle = playing ? media.can_pause : media.can_play;
  const send = (action: MediaAction) => void command({ type: "media", stream_id: stream.id, action });
  const name = stream.app_name;

  const side =
    "grid size-11 place-items-center rounded-full text-text transition hover:bg-surface-2 active:scale-95 disabled:opacity-30 disabled:hover:bg-transparent";
  return (
    <div className="flex items-center gap-1" role="group" aria-label={`${name} playback`}>
      <button type="button" className={side} disabled={!media.can_previous} onClick={() => send("previous")} aria-label={`Previous track in ${name}`}>
        <PrevIcon size={18} />
      </button>
      <button
        type="button"
        className="grid size-12 place-items-center rounded-full bg-text text-bg shadow-card transition hover:scale-105 active:scale-95 disabled:opacity-30 disabled:hover:scale-100"
        disabled={!canToggle}
        onClick={() => send(playing ? "pause" : "play")}
        aria-label={playing ? `Pause ${name}` : `Play ${name}`}
      >
        {playing ? <PauseIcon size={20} /> : <PlayIcon size={20} className="translate-x-px" />}
      </button>
      <button type="button" className={side} disabled={!media.can_next} onClick={() => send("next")} aria-label={`Next track in ${name}`}>
        <NextIcon size={18} />
      </button>
    </div>
  );
}

function DeviceChip({ device, deviceId }: { device: Device | undefined; deviceId: string | null }) {
  if (!deviceId) {
    return <span className="truncate text-sm text-faint">Not playing anywhere</span>;
  }
  return (
    <span className="inline-flex min-w-0 items-center gap-1.5 rounded-full bg-surface-2 py-1 pr-3 pl-2 text-sm font-medium text-text ring-1 ring-line">
      <DeviceKindIcon kind={device?.kind ?? "other"} size={15} className="shrink-0 text-accent" />
      <span className="truncate">{device?.name ?? deviceId}</span>
    </span>
  );
}

/** The compact card that follows the pointer while dragging. */
export function StreamPreview({ stream }: { stream: Stream }) {
  return (
    <div className="flex w-72 max-w-[80vw] cursor-grabbing items-center gap-3 rounded-[var(--radius-card)] border border-accent/60 bg-surface p-3 shadow-lift ring-4 ring-accent-soft">
      <Artwork stream={stream} size={44} />
      <div className="min-w-0">
        <div className="text-[11px] font-semibold tracking-[0.08em] text-muted uppercase">{stream.app_name}</div>
        <div className="truncate font-semibold">{streamTitle(stream)}</div>
      </div>
    </div>
  );
}

export const StreamCard = memo(function StreamCard({ stream }: { stream: Stream }) {
  const device = useApp((s) => s.devices.find((d) => d.id === stream.device_id));
  const route = useApp((s) => s.routes.find((r) => r.app_id === stream.app_id));
  const routeDevice = useApp((s) => (route ? s.devices.find((d) => d.id === route.device_id) : undefined));
  const moving = useApp((s) => s.movingStreamId === stream.id);
  const startMove = useApp((s) => s.startMove);
  const cancelMove = useApp((s) => s.cancelMove);

  const { setNodeRef, listeners, isDragging } = useDraggable({
    id: streamDragId(stream.id),
    data: { streamId: stream.id },
  });

  const title = streamTitle(stream);
  const subtitle = streamSubtitle(stream);
  const playing = stream.media ? stream.media.state === "playing" : true;
  const waitingFor =
    route && routeDevice && !routeDevice.connected && route.device_id !== stream.device_id ? routeDevice : null;

  return (
    <article
      ref={setNodeRef}
      aria-label={`${stream.app_name}: ${title}`}
      className={`group relative rounded-[var(--radius-card)] border bg-surface p-4 shadow-card transition-[border-color,box-shadow,opacity] duration-200 ${
        moving ? "border-accent ring-4 ring-accent-soft" : "border-line"
      } ${isDragging ? "opacity-40" : ""}`}
    >
      {/* Drag handle: artwork and titles. Buttons and the slider stay clickable. */}
      <div
        {...listeners}
        className="-m-2 flex cursor-grab touch-manipulation items-center gap-3 rounded-2xl p-2 select-none active:cursor-grabbing"
        title="Drag onto a device"
      >
        <Artwork stream={stream} />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2 text-[11px] font-semibold tracking-[0.08em] text-muted uppercase">
            <Equalizer playing={playing} />
            <span className="truncate">{stream.app_name}</span>
          </div>
          <h3 className="mt-0.5 truncate text-[17px] leading-snug font-semibold">{title}</h3>
          {subtitle && <p className="truncate text-sm text-muted">{subtitle}</p>}
        </div>
        <GripIcon size={18} className="shrink-0 text-faint opacity-60 transition group-hover:opacity-100" />
      </div>

      {stream.media && (
        <div className="mt-3 flex justify-center">
          <MediaControls stream={stream} />
        </div>
      )}

      <div className="mt-2">
        <VolumeSlider
          value={stream.volume}
          muted={stream.muted}
          label={`${stream.app_name} volume`}
          onChange={(level) => void command({ type: "set_volume", target: { stream: stream.id }, level })}
        />
      </div>

      <div className="mt-2 flex items-center gap-2 border-t border-line pt-3">
        <div className="min-w-0 flex-1">
          <DeviceChip device={device} deviceId={stream.device_id} />
          {waitingFor && (
            <p className="mt-1 truncate text-xs text-warn">Moves to {waitingFor.name} when it connects</p>
          )}
        </div>
        {route && (
          <button
            type="button"
            onClick={() => void command({ type: "unroute", stream_id: stream.id })}
            className="grid size-11 shrink-0 place-items-center rounded-full text-muted transition hover:bg-surface-2 hover:text-text active:scale-95"
            aria-label={`Reset ${stream.app_name} to the default device`}
            title="Reset to default device"
          >
            <ResetIcon size={18} />
          </button>
        )}
        <button
          type="button"
          aria-pressed={moving}
          onClick={() => (moving ? cancelMove() : startMove(stream.id))}
          className={`inline-flex h-11 shrink-0 items-center gap-2 rounded-full px-4 text-sm font-semibold transition active:scale-95 ${
            moving
              ? "bg-accent text-accent-ink"
              : "bg-surface-2 text-text ring-1 ring-line hover:ring-line-strong"
          }`}
        >
          <MoveIcon size={16} />
          {moving ? "Pick a device" : "Move"}
        </button>
      </div>
    </article>
  );
});
