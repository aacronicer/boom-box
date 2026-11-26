// SPDX-License-Identifier: Apache-2.0
// A source: one app playing sound, shown as its own cassette deck — the tape
// behind a smoked door, a row of piano keys under it, then its volume fader and
// the speakers it plays on — like the twin decks of an 80s boom box.

import type { Device, MediaAction, Stream } from "@boombox/protocol";
import { useDraggable } from "@dnd-kit/core";
import { memo, useState } from "react";

import { command } from "../lib/client";
import { initials, safeArtwork, streamSubtitle, streamTitle } from "../lib/format";
import { type DeviceChip as DeviceChipInfo, chipName, streamChips, streamNoun, summarize } from "../lib/routing";
import { useApp } from "../store";
import { NextIcon, PauseIcon, PlayIcon, PrevIcon, ResetIcon, SpeakersIcon } from "./Icons";
import { VolumePlate } from "./VolumeSlider";

export const streamDragId = (id: string) => `stream:${id}`;

/** Album art, or the app's initials on a dark tile. */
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
        className="shrink-0 rounded-[3px] object-cover shadow-[0_1px_2px_rgba(0,0,0,0.5)]"
        style={style}
      />
    );
  }
  return (
    <div
      aria-hidden="true"
      className="grid shrink-0 place-items-center rounded-[3px] bg-[#2a2620] font-legend font-bold text-[#efe6d2]"
      style={{ ...style, fontSize: Math.max(11, size * 0.34) }}
    >
      {initials(stream.app_name)}
    </div>
  );
}

/**
 * A tape reel: a static pack of tape with a hub on top. The hub is its own
 * HTML layer, so turning it doesn't repaint the cassette.
 */
function Reel({ pack, second }: { pack: number; second?: boolean }) {
  return (
    <div className="relative aspect-square h-full" aria-hidden="true">
      <svg viewBox="0 0 40 40" className="absolute inset-0 size-full">
        <circle cx="20" cy="20" r={pack} fill="#6b4a33" />
        <circle cx="20" cy="20" r={pack} fill="none" stroke="#000" strokeOpacity=".35" />
      </svg>
      <div className={`reel absolute inset-0 ${second ? "reel-b" : ""}`}>
        <svg viewBox="0 0 40 40" className="size-full">
          <circle cx="20" cy="20" r="8.5" fill="#e6e1d6" />
          {[0, 60, 120].map((a) => (
            <rect key={a} x="19" y="12.5" width="2" height="15" fill="#1a1a1a" transform={`rotate(${a} 20 20)`} />
          ))}
          <circle cx="20" cy="20" r="3.4" fill="#e6e1d6" />
          <circle cx="20" cy="20" r="1.6" fill="#1a1a1a" />
        </svg>
      </div>
    </div>
  );
}

/** Label stripes, picked per app so each tape looks like its own cassette. */
const LABELS = [
  ["#ff5a36", "#f2a33a"],
  ["#2f6fdf", "#5ec8f0"],
  ["#1f9d6b", "#c6d84a"],
  ["#d6336c", "#f08bb4"],
  ["#7048e8", "#b197fc"],
  ["#e8590c", "#ffd43b"],
] as const;

export function labelColors(appId: string): readonly [string, string] {
  let h = 0;
  for (const ch of appId) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return LABELS[h % LABELS.length]!;
}

/** The cassette itself: shell, paper label, reel window. */
function Cassette({ stream, track, playing }: { stream: Stream; track: string; playing: boolean }) {
  const [stripe, stripe2] = labelColors(stream.app_id);

  return (
    <div className={`relative rounded-[10px] border border-black bg-[linear-gradient(180deg,#2c2c31,#19191c)] p-2 shadow-[inset_0_1px_0_rgba(255,255,255,0.12),0_3px_8px_rgba(0,0,0,0.5)] ${playing ? "is-playing" : ""}`}>
      {/* screws */}
      {["top-1 left-1", "top-1 right-1", "bottom-1 left-1", "bottom-1 right-1"].map((p) => (
        <span key={p} className={`absolute ${p} size-1.5 rounded-full bg-[#55555c] shadow-[inset_0_0_0_1px_#000]`} aria-hidden="true" />
      ))}
      {/* paper label */}
      <div className="relative overflow-hidden rounded-[5px] bg-[#f1e9d6] px-2.5 pt-1.5 pb-2 text-[#1e1b16]">
        <div className="absolute inset-x-0 top-0 h-1" style={{ background: stripe }} aria-hidden="true" />
        <div className="absolute inset-x-0 top-1 h-0.5" style={{ background: stripe2 }} aria-hidden="true" />
        <div className="mt-1.5 flex min-w-0 items-center gap-2.5">
          <span className="grid size-6 shrink-0 place-items-center rounded-[3px] bg-[#1e1b16] font-legend text-[13px] font-bold text-[#f1e9d6]" aria-hidden="true">
            A
          </span>
          <div className="min-w-0 flex-1">
            <h3 className="truncate font-marker text-[19px] leading-[1.15]">{stream.app_name}</h3>
            <p className="truncate text-[12px] leading-tight text-[#4a4438]">{track || " "}</p>
          </div>
          <Artwork stream={stream} size={40} />
        </div>
      </div>
      {/* reel window */}
      <div className="mx-auto mt-2 flex h-11 w-[min(68%,240px)] items-center justify-between rounded-[22px] bg-[#1b1712] px-3 shadow-[inset_0_2px_6px_rgba(0,0,0,0.9),0_1px_0_rgba(255,255,255,0.08)]" aria-hidden="true">
        <div className="h-9">
          <Reel pack={playing ? 16 : 18} />
        </div>
        <div className="mx-1 mb-[7px] h-px flex-1 self-end bg-[#6b4a33]" />
        <div className="h-9">
          <Reel pack={playing ? 13 : 11} second />
        </div>
      </div>
    </div>
  );
}

/**
 * The deck's piano keys, full width under the door: REW, PLAY/PAUSE, FF and
 * ROUTE, with their names printed on the deck above them. An app without
 * media controls keeps the transport keys, unlit and disabled, like a deck
 * with no tape loaded.
 */
function DeckKeys({ stream, picking, onRoute }: { stream: Stream; picking: boolean; onRoute: () => void }) {
  const media = stream.media;
  const playing = media?.state === "playing";
  const canToggle = media ? (playing ? media.can_pause : media.can_play) : false;
  const send = (action: MediaAction) => void command({ type: "media", stream_id: stream.id, action });
  const name = stream.app_name;
  const legends = ["Rew", playing ? "Pause" : "Play", "FF", "Route"];
  // A browser's one media session belongs to another of its tabs: say why
  // these keys are off instead of letting them drive that tab.
  const sessionElsewhere = useApp(
    (s) => !media && s.streams.some((x) => x.app_id === stream.app_id && x.id !== stream.id && x.media !== null),
  );

  return (
    <div className="flex flex-col gap-1">
      <div className="deck-keys" aria-hidden="true">
        {legends.map((l) => (
          <span key={l} className="legend text-center text-[10px] text-ink-2">
            {l}
          </span>
        ))}
      </div>
      <div
        className="deck-keys keybank"
        role="group"
        aria-label={`${name} controls`}
        title={sessionElsewhere ? `${name} only lets Boom Box control the ${streamNoun(stream.app_id)} it reports as playing` : undefined}
      >
        <button type="button" className="key" disabled={!media?.can_previous} onClick={() => send("previous")} aria-label={`Previous track in ${name}`}>
          <PrevIcon size={18} />
        </button>
        <button
          type="button"
          className="key key-main"
          disabled={!canToggle}
          onClick={() => send(playing ? "pause" : "play")}
          aria-label={playing ? `Pause ${name}` : `Play ${name}`}
        >
          {playing ? <PauseIcon size={18} /> : <PlayIcon size={18} />}
        </button>
        <button type="button" className="key" disabled={!media?.can_next} onClick={() => send("next")} aria-label={`Next track in ${name}`}>
          <NextIcon size={18} />
        </button>
        <button
          type="button"
          className="key"
          aria-haspopup="dialog"
          data-picker-for={stream.id}
          aria-expanded={picking}
          aria-label={`Route ${name} to speakers`}
          title="Pick the speakers this app plays on"
          onClick={onRoute}
        >
          <SpeakersIcon size={18} />
        </button>
      </div>
    </div>
  );
}

function Tag({ chip, label }: { chip: DeviceChipInfo; label: string }) {
  const name = chip.device?.name ?? chip.id;
  const note = chip.offline ? (chip.playing ? "offline" : "offline, joins when it connects") : "";
  return (
    <li className={`tag max-w-[11rem] ${chip.offline ? "text-ink-2" : ""}`} title={note ? `${name} (${note})` : name}>
      <span className={`lamp ${chip.offline ? "lamp-off" : "lamp-on"}`} aria-hidden="true" />
      <span className="truncate">{label}</span>
      {note && <span className="sr-only">, {note}</span>}
    </li>
  );
}

/** Where a stream plays: one tag per speaker, "+N" past two. */
function Outputs({ chips, devices }: { chips: DeviceChipInfo[]; devices: Device[] }) {
  const nowhere = !chips.some((c) => c.playing);
  if (chips.length === 0) {
    return <span className="truncate text-[13px] text-ink-2">Not playing on a speaker</span>;
  }
  const { shown, more } = summarize(chips, 2);
  const rest = chips.slice(shown.length).map((c) => c.device?.name ?? c.id);
  return (
    <ul className="flex min-w-0 flex-wrap items-center gap-1.5" aria-label={nowhere ? "Saved speakers" : "Playing on"}>
      {nowhere && <li className="min-w-0 truncate text-[13px] text-ink-2">Not playing on a speaker</li>}
      {shown.map((c) => (
        <Tag key={c.id} chip={c} label={chipName(c.id, devices)} />
      ))}
      {more > 0 && (
        <li className="tag vfd" title={rest.join(", ")}>
          <span aria-hidden="true">+{more}</span>
          <span className="sr-only">and {rest.join(", ")}</span>
        </li>
      )}
    </ul>
  );
}

/** The little cassette that follows the pointer while dragging. */
export function StreamPreview({ stream }: { stream: Stream }) {
  return (
    <div className="w-64 max-w-[80vw] cursor-grabbing rounded-[8px] border border-black bg-[linear-gradient(180deg,#2c2c31,#19191c)] p-1.5 shadow-[var(--sheet-shadow)] outline-2 outline-accent">
      <div className="rounded-[4px] border-t-4 bg-[#f1e9d6] px-2 py-1.5 text-[#1e1b16]" style={{ borderTopColor: labelColors(stream.app_id)[0] }}>
        <div className="truncate font-marker text-[16px] leading-tight">{stream.app_name}</div>
        <div className="truncate text-[11px] text-[#4a4438]">{streamTitle(stream)}</div>
      </div>
    </div>
  );
}

/** Deck names, printed on each deck's bezel: A, B, … Z, then 27, 28, … */
export function deckName(index: number): string {
  return index < 26 ? String.fromCharCode(65 + index) : String(index + 1);
}

export const StreamCard = memo(function StreamCard({ stream, index = 0 }: { stream: Stream; index?: number }) {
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
  const deck = deckName(index);

  return (
    <article
      ref={setNodeRef}
      aria-label={`Deck ${deck}, ${stream.app_name}: ${title}${stream.media ? (playing ? ", playing" : ", paused") : ""}`}
      className={`deck transition-opacity ${isDragging ? "opacity-40" : ""}`}
    >
      {/* Narrow: head, door, keys, volume, outputs stacked. Wide (a deck alone on
          its row): the door on the left, the controls on the right. */}
      <div className="grid grid-cols-1 gap-2.5 @min-[36rem]:grid-cols-2 @min-[36rem]:gap-x-4 [&>*]:min-w-0">
        {/* Printed on the bezel: the deck's name and its PLAY lamp. */}
        <div className="flex items-center gap-2 px-1 @min-[36rem]:col-span-2" aria-hidden="true">
          <span className="legend text-[11px] text-ink">Deck {deck}</span>
          <span className="h-px flex-1 bg-rule" />
          <span className={`lamp ${playing ? "lamp-on" : ""}`} />
          <span className="legend text-[10px] text-ink-2">{stream.media ? (playing ? "Play" : "Pause") : "Live"}</span>
        </div>

        {/* The door, with the tape behind it. The tape is the drag handle. */}
        <div className={`deck-door ${picking ? "outline-2 outline-offset-4 outline-accent" : ""}`}>
          <div
            {...listeners}
            className="cursor-grab touch-manipulation select-none active:cursor-grabbing"
            title="Drag onto a speaker to play only there"
          >
            <Cassette stream={stream} track={track} playing={playing} />
          </div>
        </div>

        <div className="flex min-w-0 flex-col gap-2.5 @min-[36rem]:justify-center">
          <DeckKeys stream={stream} picking={picking} onRoute={() => openPicker(stream.id)} />

          <VolumePlate
            value={stream.volume}
            muted={stream.muted}
            label={`${stream.app_name} volume`}
            onChange={(level) => void command({ type: "set_volume", target: { stream: stream.id }, level })}
          />

          <div className="flex min-h-11 min-w-0 items-center gap-2.5 px-1">
            <span className="legend shrink-0 text-[11px] text-ink-2" aria-hidden="true">
              Out
            </span>
            <Outputs chips={chips} devices={devices} />
            {stream.pinned && (
              <span
                className="vfd ml-auto shrink-0 text-[11px] tracking-[0.06em] uppercase"
                title={`Routed on its own; ${stream.app_name}'s other ${streamNoun(stream.app_id)}s are unaffected`}
              >
                This {streamNoun(stream.app_id)} only
              </span>
            )}
            {(route || stream.pinned) && (
              <button
                type="button"
                onClick={() => void command({ type: "unroute", stream_id: stream.id })}
                className={`key key-square key-ghost -mr-2 ${stream.pinned ? "" : "ml-auto"}`}
                aria-label={
                  stream.pinned
                    ? `Let this ${streamNoun(stream.app_id)} follow ${stream.app_name} again`
                    : `Reset ${stream.app_name} to the default speaker`
                }
                title={stream.pinned ? `Follow ${stream.app_name} again` : "Reset to default speaker"}
              >
                <ResetIcon size={16} />
              </button>
            )}
          </div>
        </div>
      </div>
    </article>
  );
});
