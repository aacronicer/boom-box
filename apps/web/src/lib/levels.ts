// SPDX-License-Identifier: Apache-2.0
// Live output levels for the VU needles. They arrive ~20 times a second, so
// they bypass the React store: the meters subscribe here and move their
// needles directly, and nothing else re-renders.

import type { Levels } from "@boombox/protocol";

export const SILENT: Levels = { left: 0, right: 0 };

/** Needle travel in degrees from upright: rest at −48°, pinned at +48°. */
export const NEEDLE_REST = -48;
export const NEEDLE_MAX = 48;

/** The needle's scale in dBFS (RMS): rests at the bottom, pins at the top. */
export const SCALE_BOTTOM_DB = -50;
export const SCALE_TOP_DB = -3;

/**
 * Where the needle points for a level (0–100 = −60…0 dBFS, see `Levels`).
 * Tuned on real playback: film dialogue (about −35…−25 dBFS RMS) swings
 * around the middle, mastered music (about −14…−8) reaches the red (+24° at
 * about −15 dBFS), and only very loud passages pin it.
 */
export function needleAngle(level: number): number {
  const db = (Math.min(100, Math.max(0, level)) / 100) * 60 - 60;
  const t = (db - SCALE_BOTTOM_DB) / (SCALE_TOP_DB - SCALE_BOTTOM_DB);
  return NEEDLE_REST + Math.min(1, Math.max(0, t)) * (NEEDLE_MAX - NEEDLE_REST);
}

type Listener = (levels: Levels) => void;

let current: Levels = SILENT;
const listeners = new Set<Listener>();

export function setLevels(next: Levels): void {
  if (next.left === current.left && next.right === current.right) return;
  current = next;
  for (const fn of listeners) fn(next);
}

export function currentLevels(): Levels {
  return current;
}

/** Calls `fn` on every change (and once now). Returns the unsubscribe. */
export function subscribeLevels(fn: Listener): () => void {
  listeners.add(fn);
  fn(current);
  return () => listeners.delete(fn);
}

/** Whether this page should receive levels: only while someone can see the meters. */
export function wantLevels(doc: { visibilityState: string }): boolean {
  return doc.visibilityState === "visible";
}
