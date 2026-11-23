// SPDX-License-Identifier: Apache-2.0
import type { Device, MediaAction, Stream } from "@boombox/protocol";
import { useDraggable } from "@dnd-kit/core";
import { memo, useState } from "react";

import { command } from "../lib/client";
import { appHue, initials, safeArtwork, streamSubtitle, streamTitle } from "../lib/format";
import { type DeviceChip as DeviceChipInfo, chipName, streamChips, summarize } from "../lib/routing";
import { useApp } from "../store";
import {
  DeviceKindIcon,
  GripIcon,
  NextIcon,
  OfflineIcon,
  PauseIcon,
  PlayIcon,
  PrevIcon,
  ResetIcon,
  SpeakersIcon,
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

function Chip({ chip, label }: { chip: DeviceChipInfo; label: string }) {
  const name = chip.device?.name ?? chip.id;
  const note = chip.offline ? (chip.playing ? "offline" : "offline, joins when it connects") : "";
  return (
    <li
      className={`inline-flex max-w-[11rem] min-w-0 items-center gap-1.5 rounded-full py-1 pr-3 pl-2 text-sm font-medium ring-1 ${
        chip.offline ? "bg-transparent text-faint ring-line" : "bg-surface-2 text-text ring-line"
      }`}
      title={note ? `${name} (${note})` : name}
    >
      {chip.offline ? (
        <OfflineIcon size={14} className="shrink-0" />
      ) : (
        <DeviceKindIcon kind={chip.device?.kind ?? "other"} size={15} className="shrink-0 text-accent" />
      )}
      <span className="truncate">{label}</span>
      {note && <span className="sr-only">, {note}</span>}
    </li>
  );
}

/**
 * Where a stream plays: one chip per device, "+N" past two. Saved devices
 * that are offline follow as dimmed chips; they join when they connect.
 */
function PlaysOn({ chips, devices }: { chips: DeviceChipInfo[]; devices: Device[] }) {
  const nowhere = !chips.some((c) => c.playing);
  if (chips.length === 0) {
    return <span className="truncate text-sm text-faint">Not playing on a device</span>;
  }
  const { shown, more } = summarize(chips, 2);
  const rest = chips.slice(shown.length).map((c) => c.device?.name ?? c.id);
  return (
    <ul className="flex min-w-0 flex-wrap items-center gap-1.5" aria-label={nowhere ? "Saved devices" : "Playing on"}>
      {nowhere && <li className="min-w-0 truncate text-sm text-faint">Not playing on a device</li>}
      {shown.map((c) => (
        <Chip key={c.id} chip={c} label={chipName(c.id, devices)} />
      ))}
      {more > 0 && (
        <li
          className="rounded-full bg-surface-2 px-2.5 py-1 text-sm font-semibold text-muted tabular-nums ring-1 ring-line"
          title={rest.join(", ")}
        >
          <span aria-hidden="true">+{more}</span>
          <span className="sr-only">and {rest.join(", ")}</span>
        </li>
      )}
    </ul>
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
  const route = useApp((s) => s.routes.find((r) => r.app_id === stream.app_id));
  const devices = useApp((s) => s.devices);
  const picking = useApp((s) => s.pickerStreamId === stream.id);
  const openPicker = useApp((s) => s.openPicker);

  const { setNodeRef, listeners, isDragging } = useDraggable({
    id: streamDragId(stream.id),
    data: { streamId: stream.id },
  });

  const title = streamTitle(stream);
  const subtitle = streamSubtitle(stream);
  const playing = stream.media ? stream.media.state === "playing" : true;
  const chips = streamChips(stream, route, devices);

  return (
    <article
      ref={setNodeRef}
      aria-label={`${stream.app_name}: ${title}`}
      className={`group relative min-w-0 rounded-[var(--radius-card)] border bg-surface p-4 shadow-card transition-[border-color,box-shadow,opacity] duration-200 ${
        picking ? "border-accent ring-4 ring-accent-soft" : "border-line"
      } ${isDragging ? "opacity-40" : ""}`}
    >
      {/* Drag handle: artwork and titles. Buttons and the slider stay clickable. */}
      <div
        {...listeners}
        className="-m-2 flex cursor-grab touch-manipulation items-center gap-3 rounded-2xl p-2 select-none active:cursor-grabbing"
        title="Drag onto a device to play only there"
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

      {/* Chips and actions share a row when there's room; on a phone the actions wrap below. */}
      <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-line pt-3">
        <div className="min-w-[min(100%,13rem)] flex-1">
          <PlaysOn chips={chips} devices={devices} />
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-2">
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
            aria-haspopup="dialog"
            data-picker-for={stream.id}
            aria-expanded={picking}
            onClick={() => openPicker(stream.id)}
            className="inline-flex h-11 shrink-0 items-center gap-2 rounded-full bg-surface-2 px-4 text-sm font-semibold text-text ring-1 ring-line transition hover:ring-line-strong active:scale-95"
          >
            <SpeakersIcon size={16} />
            Play on…
            <span className="sr-only"> (choose devices for {stream.app_name})</span>
          </button>
        </div>
      </div>
    </article>
  );
});
