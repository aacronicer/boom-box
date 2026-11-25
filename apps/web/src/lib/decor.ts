// SPDX-License-Identifier: Apache-2.0
// The boom box's moving parts (turning reels, VU needles on the real output
// level) run all the time. WebKitGTK often composites on the CPU, so they
// stand still whenever that would hurt: while a fader is being dragged (the
// drag gets every frame) and while the window is hidden.

const PAUSED = "decor-paused";

/** Whether decoration should stand still right now. */
export function shouldPause(state: { adjusting: boolean; hidden: boolean }): boolean {
  return state.adjusting || state.hidden;
}

/** Whether decoration is paused on this page right now (see `installDecorPause`). */
export function decorPaused(doc: Document = document): boolean {
  return doc.documentElement.classList.contains(PAUSED);
}

export function installDecorPause(doc: Document = document): () => void {
  const state = { adjusting: false, hidden: doc.visibilityState === "hidden" };
  const apply = () => doc.documentElement.classList.toggle(PAUSED, shouldPause(state));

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
