// SPDX-License-Identifier: Apache-2.0
// The boom box's moving decoration (reels, VU needles) is cheap only on a
// GPU. WebKitGTK often composites on the CPU, where a continuous animation
// costs a full core and makes faders stutter. So:
// - by default nothing loops: needles settle to a steady "playing" position
//   and reels turn for a moment when a tape starts or changes track;
// - the FX key turns on continuous animation (remembered on this device);
// - decoration always pauses while a fader is dragged or the window is hidden.

import { useEffect, useState } from "react";

import { readItem, writeItem } from "./storage";

const PAUSED = "decor-paused";
const STILL = "decor-still";
const FX_KEY = "boombox.fx";

/** Whether decoration should stand still right now. */
export function shouldPause(state: { adjusting: boolean; hidden: boolean }): boolean {
  return state.adjusting || state.hidden;
}

/** The FX setting from storage: on only if explicitly turned on. */
export function parseFx(stored: string | null): boolean {
  return stored === "on";
}

function applyFx(on: boolean, doc: Document = document) {
  doc.documentElement.classList.toggle(STILL, !on);
}

/** The FX key's state, applied to the page and remembered on this device. */
export function useFx(): [boolean, (on: boolean) => void] {
  const [on, setOn] = useState(() => parseFx(readItem(FX_KEY)));
  useEffect(() => applyFx(on), [on]);
  const set = (next: boolean) => {
    writeItem(FX_KEY, next ? "on" : "off");
    setOn(next);
  };
  return [on, set];
}

export function installDecorPause(doc: Document = document): () => void {
  const state = { adjusting: false, hidden: doc.visibilityState === "hidden" };
  const apply = () => doc.documentElement.classList.toggle(PAUSED, shouldPause(state));
  applyFx(parseFx(readItem(FX_KEY)), doc);

  const onDown = (e: Event) => {
    const t = e.target as Element | null;
    if (t?.closest?.(".fader")) {
      state.adjusting = true;
      apply();
    }
  };
  const onUp = () => {
    if (!state.adjusting) return;
    state.adjusting = false;
    apply();
  };
  const onVisibility = () => {
    state.hidden = doc.visibilityState === "hidden";
    apply();
  };

  doc.addEventListener("pointerdown", onDown, true);
  doc.addEventListener("pointerup", onUp, true);
  doc.addEventListener("pointercancel", onUp, true);
  doc.addEventListener("visibilitychange", onVisibility);
  apply();
  return () => {
    doc.removeEventListener("pointerdown", onDown, true);
    doc.removeEventListener("pointerup", onUp, true);
    doc.removeEventListener("pointercancel", onUp, true);
    doc.removeEventListener("visibilitychange", onVisibility);
    doc.documentElement.classList.remove(PAUSED);
  };
}
