// SPDX-License-Identifier: Apache-2.0
// The whole window is a boom box (docs/DESIGN.md): handle, case, radio band,
// two speakers and a console with the tape deck, speakers and memory.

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
import type { PointerEvent as ReactPointerEvent } from "react";
import { useState } from "react";
import { useShallow } from "zustand/react/shallow";

import { BoomboxShell, Panel, VuMeters } from "./components/Boombox";
import { DeviceCard } from "./components/DeviceCard";
import { GetAppSheet } from "./components/GetAppSheet";
import { InstallHint } from "./components/InstallHint";
import { DevicePicker } from "./components/DevicePicker";
import { Header } from "./components/Header";
import { NotPaired } from "./components/NotPaired";
import { PairingModal } from "./components/PairingModal";
import { PairRequestPrompt } from "./components/PairRequestPrompt";
import { SavedRoutes } from "./components/SavedRoutes";
import { ScanKey } from "./components/ScanKey";
import { StreamCard, StreamPreview } from "./components/StreamCard";
import { Toasts } from "./components/Toasts";
import { UpdateBanner } from "./components/UpdateBanner";
import { command } from "./lib/client";
import { routesAlone } from "./lib/routing";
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

/** Prefer the row under the pointer; fall back to overlap for touch. */
const collision: CollisionDetection = (args) => {
  const hits = pointerWithin(args);
  return hits.length > 0 ? hits : rectIntersection(args);
};

const prefersReducedMotion = () =>
  typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A dark row while the first snapshot loads. */
function Placeholder() {
  return (
    <div className="flex items-center gap-3 py-4" aria-hidden="true">
      <div className="size-11 rounded-full bg-panel-2" />
      <div className="flex-1 space-y-2">
        <div className="h-3 w-1/3 rounded-sm bg-panel-2" />
        <div className="h-3 w-2/3 rounded-sm bg-panel-2" />
      </div>
    </div>
  );
}

function Empty({ legend, text }: { legend: string; text: string }) {
  return (
    <div className="py-6">
      <p className="vfd text-[13px] font-medium tracking-[0.06em] uppercase">{legend}</p>
      <p className="mt-1.5 max-w-sm text-[13px] text-ink-2">{text}</p>
    </div>
  );
}

function Dashboard() {
  const hasSnapshot = useApp((s) => s.hasSnapshot);
  const streams = useApp((s) => s.streams);
  // Only speakers that are here now. The core also remembers absent ones (for
  // saved routes), but listing them is clutter.
  const devices = useApp(useShallow((s) => s.devices.filter((d) => d.connected)));
  const status = useApp((s) => s.status);
  const [dragId, setDragId] = useState<string | null>(null);

  const sensors = useSensors(
    useSensor(MouseAndPenSensor, { activationConstraint: { distance: 6 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 180, tolerance: 8 } }),
  );

  const onDragStart = (e: DragStartEvent) => {
    setDragId((e.active.data.current?.streamId as string | undefined) ?? null);
    navigator.vibrate?.(8);
  };

  const onDragEnd = (e: DragEndEvent) => {
    setDragId(null);
    const streamId = e.active.data.current?.streamId as string | undefined;
    const deviceId = e.over?.data.current?.deviceId as string | undefined;
    if (streamId && deviceId) {
      // A drop means "only here": it replaces the app's whole device set, or
      // just this tab's when the app has several streams (browser tabs).
      const { streams } = useApp.getState();
      const stream = streams.find((s) => s.id === streamId);
      const alone = stream ? routesAlone(streams, stream) : false;
      void command({ type: "route", stream_id: streamId, device_ids: [deviceId], only_stream: alone });
    }
  };

  const dragged = dragId ? streams.find((s) => s.id === dragId) : undefined;
  const stale = hasSnapshot && status !== "online";
  const live = status === "online" && streams.some((s) => s.media?.state === "playing");
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

  return (
    <DndContext
      sensors={sensors}
      collisionDetection={collision}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragCancel={() => setDragId(null)}
      accessibility={{
        screenReaderInstructions: {
          draggable: "Use the Route key on a tape to pick one or more speakers.",
        },
      }}
    >
      <UpdateBanner />
      <BoomboxShell top={<Header />}>
        <main className={`flex min-w-0 flex-col gap-5 transition-opacity ${stale ? "opacity-60" : ""}`} aria-busy={!hasSnapshot}>
          {stale && (
            <div className="vfd-glass flex flex-wrap items-center gap-2.5 px-3 py-2.5 text-[13px]" role="status">
              <span className="lamp lamp-off lamp-blink" aria-hidden="true" />
              <span className="vfd tracking-[0.06em] uppercase">Link lost</span>
              <span className="min-w-0 flex-1 text-ink-2">Reconnecting to your computer…</span>
              {/* On a phone: the computer may have a new address; its new QR fixes that. */}
              {touch && <ScanKey label="New code" className="-my-1" />}
            </div>
          )}

          <InstallHint />

          <VuMeters live={live} />

          <div className="grid min-w-0 gap-5 2xl:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
            <Panel id="deck-title" title="Tape deck" note="Apps playing" hint="Drag a tape onto a speaker">
              {/* One deck per app: two per row when the panel is wide enough (twin
                  decks), one when it isn't. A deck alone on its row (the last of an
                  odd count) spans it. Sized by the panel, not the window. */}
              <div className="@container py-4">
              <div className="grid grid-cols-1 gap-4 @min-[34rem]:grid-cols-2 [&>*]:min-w-0 @min-[34rem]:[&>*:nth-child(odd):last-child]:col-span-2">
                {!hasSnapshot ? (
                  <>
                    <Placeholder />
                    <Placeholder />
                  </>
                ) : streams.length === 0 ? (
                  <div className="col-span-full">
                    <Empty legend="No tapes" text="Play music, a video or a game on this computer and it shows up here." />
                  </div>
                ) : (
                  streams.map((s, i) => <StreamCard key={s.id} stream={s} index={i} />)
                )}
              </div>
              </div>
            </Panel>

            <div className="flex min-w-0 flex-col gap-5">
              <Panel id="speakers-title" title="Speakers" note="Outputs">
                <div className="divide-y divide-rule">
                  {!hasSnapshot ? (
                    <>
                      <Placeholder />
                      <Placeholder />
                    </>
                  ) : devices.length === 0 ? (
                    <Empty legend="No speakers" text="Connect headphones or a speaker to this computer and it shows up here." />
                  ) : (
                    devices.map((d) => <DeviceCard key={d.id} device={d} dragging={dragId !== null} />)
                  )}
                </div>
              </Panel>
              {hasSnapshot && <SavedRoutes />}
            </div>
          </div>
        </main>
      </BoomboxShell>

      <DragOverlay dropAnimation={prefersReducedMotion() ? null : undefined}>
        {dragged ? <StreamPreview stream={dragged} /> : null}
      </DragOverlay>

      <Toasts />
      <DevicePicker />
      <PairingModal />
      <GetAppSheet />
      <PairRequestPrompt />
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
        <Toasts />
      </>
    );
  }
  return <Dashboard />;
}
