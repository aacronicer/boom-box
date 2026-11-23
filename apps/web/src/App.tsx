// SPDX-License-Identifier: Apache-2.0
import {
  DndContext,
  type DragEndEvent,
  DragOverlay,
  type DragStartEvent,
  PointerSensor,
  TouchSensor,
  pointerWithin,
  rectIntersection,
  type CollisionDetection,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import type { ReactNode, PointerEvent as ReactPointerEvent } from "react";
import { useEffect, useState } from "react";

import { DeviceCard } from "./components/DeviceCard";
import { Header } from "./components/Header";
import { CloseIcon, MusicIcon, OfflineIcon, SpeakerIcon } from "./components/Icons";
import { NotPaired } from "./components/NotPaired";
import { PairingModal } from "./components/PairingModal";
import { SavedRoutes, SectionTitle } from "./components/SavedRoutes";
import { StreamCard, StreamPreview } from "./components/StreamCard";
import { Toasts } from "./components/Toasts";
import { command } from "./lib/client";
import { useApp } from "./store";

/**
 * Mouse and pen drags start after a few pixels. Touch is left to the
 * TouchSensor, which waits for a short press so the page still scrolls.
 */
class MouseAndPenSensor extends PointerSensor {
  static override activators: typeof PointerSensor.activators = [
    {
      eventName: "onPointerDown",
      handler: ({ nativeEvent }: ReactPointerEvent) =>
        nativeEvent.pointerType !== "touch" && nativeEvent.isPrimary && nativeEvent.button === 0,
    },
  ];
}

/** Prefer the card under the pointer; fall back to overlap for touch. */
const collision: CollisionDetection = (args) => {
  const hits = pointerWithin(args);
  return hits.length > 0 ? hits : rectIntersection(args);
};

const prefersReducedMotion = () =>
  typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

function Skeleton({ lines = 2 }: { lines?: number }) {
  return (
    <div className="rounded-[var(--radius-card)] border border-line bg-surface p-4 shadow-card" aria-hidden="true">
      <div className="flex items-center gap-3">
        <div className="skeleton size-14 rounded-2xl" />
        <div className="flex-1 space-y-2">
          <div className="skeleton h-3 w-1/3 rounded-full" />
          <div className="skeleton h-4 w-2/3 rounded-full" />
        </div>
      </div>
      {Array.from({ length: lines }, (_, i) => (
        <div key={i} className="skeleton mt-4 h-2 rounded-full" />
      ))}
    </div>
  );
}

function Empty({ icon, title, text }: { icon: ReactNode; title: string; text: string }) {
  return (
    <div className="flex flex-col items-center rounded-[var(--radius-card)] border border-dashed border-line-strong px-6 py-10 text-center">
      <span className="grid size-12 place-items-center rounded-2xl bg-surface-2 text-muted">{icon}</span>
      <p className="mt-4 font-semibold">{title}</p>
      <p className="mt-1 max-w-xs text-sm text-muted">{text}</p>
    </div>
  );
}

function MoveBanner() {
  const moving = useApp((s) => s.streams.find((x) => x.id === s.movingStreamId));
  const cancel = useApp((s) => s.cancelMove);
  if (!moving) return null;
  return (
    <div className="safe-x animate-rise fixed inset-x-0 bottom-0 z-40 pb-[calc(0.75rem+env(safe-area-inset-bottom))]">
      <div
        role="status"
        className="mx-auto flex max-w-md items-center gap-3 rounded-full border border-accent/50 bg-surface-2/95 py-1.5 pr-1.5 pl-5 shadow-lift backdrop-blur-xl"
      >
        <p className="min-w-0 flex-1 truncate text-sm">
          Tap a device for <span className="font-semibold">{moving.app_name}</span>
        </p>
        <button
          type="button"
          onClick={cancel}
          className="inline-flex h-11 shrink-0 items-center gap-1.5 rounded-full bg-surface-3 px-4 text-sm font-semibold hover:bg-line-strong"
        >
          <CloseIcon size={14} />
          Cancel
        </button>
      </div>
    </div>
  );
}

function Dashboard() {
  const hasSnapshot = useApp((s) => s.hasSnapshot);
  const streams = useApp((s) => s.streams);
  const devices = useApp((s) => s.devices);
  const status = useApp((s) => s.status);
  const movingStreamId = useApp((s) => s.movingStreamId);
  const cancelMove = useApp((s) => s.cancelMove);
  const [dragId, setDragId] = useState<string | null>(null);

  const sensors = useSensors(
    useSensor(MouseAndPenSensor, { activationConstraint: { distance: 6 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 180, tolerance: 8 } }),
  );

  // Tap-to-route: bring the devices into view on a phone, Escape cancels.
  useEffect(() => {
    if (!movingStreamId) return;
    const devicesEl = document.getElementById("devices");
    const wide = matchMedia("(min-width: 1024px)").matches;
    if (devicesEl && !wide) {
      const top = devicesEl.getBoundingClientRect().top;
      if (top > window.innerHeight * 0.6 || top < 0) {
        devicesEl.scrollIntoView({ behavior: prefersReducedMotion() ? "auto" : "smooth", block: "start" });
      }
    }
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && cancelMove();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [movingStreamId, cancelMove]);

  const onDragStart = (e: DragStartEvent) => {
    cancelMove();
    setDragId((e.active.data.current?.streamId as string | undefined) ?? null);
    navigator.vibrate?.(8);
  };

  const onDragEnd = (e: DragEndEvent) => {
    setDragId(null);
    const streamId = e.active.data.current?.streamId as string | undefined;
    const deviceId = e.over?.data.current?.deviceId as string | undefined;
    if (streamId && deviceId) {
      void command({ type: "route", stream_id: streamId, device_id: deviceId });
    }
  };

  const dragged = dragId ? streams.find((s) => s.id === dragId) : undefined;
  const stale = hasSnapshot && status !== "online";

  return (
    <DndContext
      sensors={sensors}
      collisionDetection={collision}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragCancel={() => setDragId(null)}
      accessibility={{
        screenReaderInstructions: {
          draggable: "Use the Move button on a stream card, then pick a device.",
        },
      }}
    >
      {stale && (
        <div className="safe-x border-b border-line bg-surface-2/70" role="status">
          <p className="mx-auto flex max-w-6xl items-center gap-2 py-2 text-sm text-muted">
            <OfflineIcon size={16} className="shrink-0 text-warn" />
            Lost the connection to your computer. Reconnecting…
          </p>
        </div>
      )}

      <main
        className={`safe-x mx-auto grid max-w-6xl gap-x-8 gap-y-10 pt-6 transition-opacity lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)] lg:pt-8 ${
          movingStreamId ? "pb-[calc(7rem+env(safe-area-inset-bottom))]" : "pb-[calc(3rem+env(safe-area-inset-bottom))]"
        } ${stale ? "opacity-60" : ""}`}
        aria-busy={!hasSnapshot}
      >
        <section aria-labelledby="playing-title" className="min-w-0">
          <SectionTitle id="playing-title" title="Playing" count={streams.length} hint="Drag a stream onto a device" />
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-1">
            {!hasSnapshot ? (
              <>
                <Skeleton lines={2} />
                <Skeleton lines={2} />
              </>
            ) : streams.length === 0 ? (
              <div className="sm:col-span-2 lg:col-span-1">
                <Empty
                  icon={<MusicIcon size={22} />}
                  title="Nothing is playing"
                  text="Start music, a video or a game on your computer and it shows up here."
                />
              </div>
            ) : (
              streams.map((s) => <StreamCard key={s.id} stream={s} />)
            )}
          </div>
        </section>

        <div className="flex min-w-0 flex-col gap-10">
          <section id="devices" aria-labelledby="devices-title" className="scroll-mt-24">
            <SectionTitle id="devices-title" title="Devices" count={devices.filter((d) => d.connected).length} />
            <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-1">
              {!hasSnapshot ? (
                <>
                  <Skeleton lines={1} />
                  <Skeleton lines={1} />
                </>
              ) : devices.length === 0 ? (
                <div className="sm:col-span-2 lg:col-span-1">
                  <Empty
                    icon={<SpeakerIcon size={22} />}
                    title="No output devices"
                    text="Connect headphones or a speaker to your computer and it appears here."
                  />
                </div>
              ) : (
                devices.map((d) => <DeviceCard key={d.id} device={d} dragging={dragId !== null} />)
              )}
            </div>
          </section>
          {hasSnapshot && <SavedRoutes />}
        </div>
      </main>

      <DragOverlay dropAnimation={prefersReducedMotion() ? null : undefined}>
        {dragged ? <StreamPreview stream={dragged} /> : null}
      </DragOverlay>

      <MoveBanner />
      <Toasts lifted={!!movingStreamId} />
      <PairingModal />
    </DndContext>
  );
}

export function App() {
  const status = useApp((s) => s.status);
  const pairingIn = useApp((s) => s.pairingIn);

  if (status === "unpaired" || pairingIn.phase === "working") {
    return (
      <>
        <NotPaired />
        <Toasts lifted={false} />
      </>
    );
  }
  return (
    <>
      <Header />
      <Dashboard />
    </>
  );
}
