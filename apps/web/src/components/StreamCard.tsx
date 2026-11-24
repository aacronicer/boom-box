// SPDX-License-Identifier: Apache-2.0
// A source: one app playing sound. Laid out as a row on the rack, not a card.

import type { Device, MediaAction, Stream } from "@boombox/protocol";
import { useDraggable } from "@dnd-kit/core";
import { memo, useState } from "react";

import { command } from "../lib/client";
import { initials, safeArtwork, streamSubtitle, streamTitle } from "../lib/format";
import { type DeviceChip as DeviceChipInfo, chipName, streamChips, summarize } from "../lib/routing";
import { useApp } from "../store";
import { GripIcon, NextIcon, PauseIcon, PlayIcon, PrevIcon, ResetIcon } from "./Icons";
import { VolumeSlider } from "./VolumeSlider";

export const streamDragId = (id: string) => `stream:${id}`;

export function Artwork({ stream, size = 44 }: { stream: Stream; size?: number }) {
  const url = safeArtwork(stream.media?.artwork_url);
  const [failed, setFailed] = useState<string | null>(null);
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
        className="shrink-0 rounded-[2px] border border-rule object-cover"
        style={style}
      />
    );
  }
  return (
    <div
      aria-hidden="true"
      className="readout grid shrink-0 place-items-center rounded-[2px] border border-rule bg-well font-medium text-ink-2"
      style={{ ...style, fontSize: Math.max(10, size * 0.3) }}
    >
      {initials(stream.app_name)}
    </div>
  );
}

function Transport({ stream }: { stream: Stream }) {
  const media = stream.media;
  if (!media) return null;
  const playing = media.state === "playing";
  const canToggle = playing ? media.can_pause : media.can_play;
  const send = (action: MediaAction) => void command({ type: "media", stream_id: stream.id, action });
  const name = stream.app_name;

  return (
    <div className="flex shrink-0 items-center gap-1" role="group" aria-label={`${name} playback`}>
      <button
        type="button"
        className="btn btn-icon"
        disabled={!media.can_previous}
        onClick={() => send("previous")}
        aria-label={`Previous track in ${name}`}
      >
        <PrevIcon size={16} />
      </button>
      <button
        type="button"
        className="btn btn-icon btn-key"
        disabled={!canToggle}
        onClick={() => send(playing ? "pause" : "play")}
        aria-label={playing ? `Pause ${name}` : `Play ${name}`}
      >
        {playing ? <PauseIcon size={16} /> : <PlayIcon size={16} />}
      </button>
      <button
        type="button"
        className="btn btn-icon"
        disabled={!media.can_next}
        onClick={() => send("next")}
        aria-label={`Next track in ${name}`}
      >
        <NextIcon size={16} />
      </button>
    </div>
  );
}

function Tag({ chip, label }: { chip: DeviceChipInfo; label: string }) {
  const name = chip.device?.name ?? chip.id;
  const note = chip.offline ? (chip.playing ? "offline" : "offline, joins when it connects") : "";
  return (
    <li
      className={`tag max-w-[11rem] ${chip.offline ? "border-rule text-ink-2" : ""}`}
      title={note ? `${name} (${note})` : name}
    >
      <span className={`led ${chip.offline ? "led-red" : "led-green"}`} aria-hidden="true" />
      <span className="truncate">{label}</span>
      {note && <span className="sr-only">, {note}</span>}
    </li>
  );
}

/**
 * Where a stream plays: one tag per device, "+N" past two. Saved devices that
 * are offline follow with a red lamp; they join when they connect.
 */
function Outputs({ chips, devices }: { chips: DeviceChipInfo[]; devices: Device[] }) {
  const nowhere = !chips.some((c) => c.playing);
  if (chips.length === 0) {
    return <span className="truncate text-[13px] text-ink-2">Not playing on a device</span>;
  }
  const { shown, more } = summarize(chips, 2);
  const rest = chips.slice(shown.length).map((c) => c.device?.name ?? c.id);
  return (
    <ul className="flex min-w-0 flex-wrap items-center gap-1.5" aria-label={nowhere ? "Saved devices" : "Playing on"}>
      {nowhere && <li className="min-w-0 truncate text-[13px] text-ink-2">Not playing on a device</li>}
      {shown.map((c) => (
        <Tag key={c.id} chip={c} label={chipName(c.id, devices)} />
      ))}
      {more > 0 && (
        <li className="tag readout text-ink-2" title={rest.join(", ")}>
          <span aria-hidden="true">+{more}</span>
          <span className="sr-only">and {rest.join(", ")}</span>
        </li>
      )}
    </ul>
  );
}

/** The compact row that follows the pointer while dragging. */
export function StreamPreview({ stream }: { stream: Stream }) {
  return (
    <div className="flex w-72 max-w-[80vw] cursor-grabbing items-center gap-3 rounded-[2px] border border-amber bg-raised p-2.5 shadow-[var(--sheet-shadow)]">
      <Artwork stream={stream} size={36} />
      <div className="min-w-0">
        <div className="truncate text-[14px] font-semibold">{stream.app_name}</div>
        <div className="truncate text-[12px] text-ink-2">{streamTitle(stream)}</div>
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
  const track = [title !== stream.app_name ? title : null, subtitle].filter(Boolean).join(" — ");

  return (
    <article
      ref={setNodeRef}
      aria-label={`${stream.app_name}: ${title}`}
      className={`group relative min-w-0 py-4 transition-[opacity,background-color] ${
        picking ? "bg-raised shadow-[inset_2px_0_0_var(--amber)]" : ""
      } ${isDragging ? "opacity-40" : ""}`}
    >
      {/* Drag handle: artwork and titles. Buttons and the meter stay clickable. */}
      <div
        {...listeners}
        className="flex cursor-grab touch-manipulation items-center gap-3 select-none active:cursor-grabbing"
        title="Drag onto an output to play only there"
      >
        <Artwork stream={stream} />
        <div className="min-w-0 flex-1">
          <h3 className="flex min-w-0 items-center gap-2 text-[15px] leading-tight font-semibold">
            <span className={`led ${stream.media && playing ? "led-amber" : ""}`} aria-hidden="true" />
            <span className="truncate">{stream.app_name}</span>
            {stream.media && <span className="sr-only">, {playing ? "playing" : "paused"}</span>}
          </h3>
          <p className="mt-1 truncate pl-4 text-[13px] text-ink-2">{track || " "}</p>
        </div>
        <GripIcon size={16} className="hidden shrink-0 text-ink-2 opacity-0 transition group-hover:opacity-100 sm:block" />
      </div>

      <div className="mt-2 flex min-w-0 items-center gap-3">
        <Transport stream={stream} />
        <VolumeSlider
          value={stream.volume}
          muted={stream.muted}
          label={`${stream.app_name} volume`}
          onChange={(level) => void command({ type: "set_volume", target: { stream: stream.id }, level })}
        />
      </div>

      <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-2">
        <div className="flex min-w-[min(100%,13rem)] flex-1 items-center gap-2.5">
          <span className="legend shrink-0 text-[12px] text-ink-2" aria-hidden="true">
            Out
          </span>
          <Outputs chips={chips} devices={devices} />
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-1.5">
          {route && (
            <button
              type="button"
              onClick={() => void command({ type: "unroute", stream_id: stream.id })}
              className="btn btn-icon btn-quiet"
              aria-label={`Reset ${stream.app_name} to the default device`}
              title="Reset to default device"
            >
              <ResetIcon size={16} />
            </button>
          )}
          <button
            type="button"
            aria-haspopup="dialog"
            data-picker-for={stream.id}
            aria-expanded={picking}
            onClick={() => openPicker(stream.id)}
            className="btn"
          >
            Route
            <span className="sr-only"> {stream.app_name} to devices</span>
          </button>
        </div>
      </div>
    </article>
  );
});
