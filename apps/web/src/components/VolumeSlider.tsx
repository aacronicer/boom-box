// SPDX-License-Identifier: Apache-2.0
import { type CSSProperties, useEffect, useMemo, useRef, useState } from "react";

import { throttle } from "../lib/throttle";
import { VolumeIcon } from "./Icons";

/** How long after the last touch the slider keeps its own value over the core's. */
const HOLD_MS = 700;
const SEND_EVERY_MS = 60;

interface Props {
  /** The core's level, 0–100. */
  value: number;
  muted: boolean;
  disabled?: boolean;
  label: string;
  onChange: (level: number) => void;
}

/**
 * Optimistic volume slider: moves instantly, sends at most every 60 ms, and
 * ignores the core's echoes while the user is still dragging.
 */
export function VolumeSlider({ value, muted, disabled, label, onChange }: Props) {
  const [local, setLocal] = useState(value);
  const holdUntil = useRef(0);
  const latest = useRef(value);
  const resync = useRef<ReturnType<typeof setTimeout> | null>(null);
  const onChangeRef = useRef(onChange);
  useEffect(() => {
    onChangeRef.current = onChange;
    latest.current = value;
  });

  const send = useMemo(() => throttle((level: number) => onChangeRef.current(level), SEND_EVERY_MS), []);
  useEffect(
    () => () => {
      send.flush();
      if (resync.current) clearTimeout(resync.current);
    },
    [send],
  );

  /** Holds the user's value for a moment, then snaps to whatever the core says. */
  const hold = () => {
    holdUntil.current = Date.now() + HOLD_MS;
    if (resync.current) clearTimeout(resync.current);
    resync.current = setTimeout(() => setLocal(latest.current), HOLD_MS + 50);
  };

  // Follow the core unless the user is mid-gesture (`hold` catches up afterwards).
  useEffect(() => {
    if (Date.now() >= holdUntil.current) setLocal(value);
  }, [value]);

  const shown = disabled ? value : local;

  return (
    <div className="flex items-center gap-3">
      <VolumeIcon muted={muted || shown === 0} size={18} className={muted ? "text-faint" : "text-muted"} />
      <input
        type="range"
        min={0}
        max={100}
        step={1}
        value={shown}
        disabled={disabled}
        aria-label={label}
        aria-valuetext={muted ? `${shown}%, muted` : `${shown}%`}
        className={`vol ${muted ? "is-muted" : ""}`}
        style={{ "--pct": `${shown}%` } as CSSProperties}
        onChange={(e) => {
          const level = Number(e.currentTarget.value);
          hold();
          setLocal(level);
          send(level);
        }}
        onPointerUp={() => {
          hold();
          send.flush();
        }}
      />
      <span className="w-9 shrink-0 text-right text-sm tabular-nums text-muted">{shown}</span>
    </div>
  );
}
