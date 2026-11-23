// SPDX-License-Identifier: Apache-2.0
// The modal shell shared by every dialog: a bottom sheet on phones, a centred
// card from `sm` up. Traps Tab, closes on Escape or a backdrop tap, and hands
// focus back to whatever had it when the sheet closes. Mount it only while open.

import { type ReactNode, type RefObject, useEffect, useRef } from "react";

const FOCUSABLE =
  "button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [href], [tabindex]:not([tabindex='-1'])";

interface Props {
  onClose: () => void;
  labelledBy: string;
  describedBy?: string;
  /** Focused on open; defaults to the first focusable element. */
  initialFocus?: RefObject<HTMLElement | null>;
  /**
   * The control that opened the sheet; focus goes back to it on close. Safari
   * doesn't focus buttons on tap, so "whatever was focused before opening"
   * can be some other card's button. Falls back to that element.
   */
  returnFocus?: () => HTMLElement | null;
  /** Extra classes for the panel (width, padding, layout). */
  className?: string;
  children: ReactNode;
}

export function Sheet({ onClose, labelledBy, describedBy, initialFocus, returnFocus, className = "", children }: Props) {
  const panelRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const returnFocusRef = useRef(returnFocus);
  returnFocusRef.current = returnFocus;

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const panel = panelRef.current;
    const target = initialFocus?.current ?? panel?.querySelector<HTMLElement>(FOCUSABLE);
    target?.focus({ preventScroll: true });

    // Keep the page behind still: on a phone, swiping the sheet's header or
    // the backdrop would otherwise scroll the dashboard underneath.
    const root = document.documentElement;
    const prevOverflow = root.style.overflow;
    const prevGutter = root.style.scrollbarGutter;
    // Keep the scrollbar's space so the page doesn't shift sideways on desktop.
    if (window.innerWidth > root.clientWidth) root.style.scrollbarGutter = "stable";
    root.style.overflow = "hidden";

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onCloseRef.current();
        return;
      }
      // Keep Tab inside the dialog (aria-modal alone doesn't stop focus).
      if (e.key !== "Tab" || !panel) return;
      const focusable = [...panel.querySelectorAll<HTMLElement>(FOCUSABLE)];
      const first = focusable[0];
      const last = focusable.at(-1);
      if (!first || !last) return;
      const active = document.activeElement;
      if (e.shiftKey && (active === first || !panel.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !panel.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      root.style.overflow = prevOverflow;
      root.style.scrollbarGutter = prevGutter;
      const opener = returnFocusRef.current?.() ?? null;
      const usable = previous && previous !== document.body && previous.isConnected ? previous : null;
      const back = opener?.isConnected ? opener : usable;
      back?.focus?.({ preventScroll: true });
    };
    // Runs once per mount: the sheet is mounted only while open.
  }, []);

  return (
    <div className="fixed inset-0 z-[60] flex items-end justify-center pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] sm:items-center sm:p-6">
      <div
        className="animate-fade absolute inset-0 bg-black/55 backdrop-blur-sm"
        onClick={() => onCloseRef.current()}
        aria-hidden="true"
      />
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        className={`animate-rise relative w-full overscroll-contain rounded-t-[1.75rem] border border-line-strong bg-surface shadow-lift sm:rounded-[1.75rem] ${className}`}
      >
        {children}
      </div>
    </div>
  );
}
