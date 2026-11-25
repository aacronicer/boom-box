// SPDX-License-Identifier: Apache-2.0
// App state: the core's snapshot kept live by events, plus connection status,
// toasts and a little UI state. `applyEvent` is the pure heart of it.

import type { Device, DeviceId, Event, FirewallStatus, NoticeLevel, SavedRoute, Stream, StreamId } from "@boombox/protocol";
import { PROTOCOL_VERSION } from "@boombox/protocol";
import { create } from "zustand";

import type { ConnectionStatus } from "./lib/connection";

export interface Toast {
  id: number;
  level: NoticeLevel;
  text: string;
  createdAt: number;
}

export type PairingState =
  | { status: "closed" }
  /** `paired`: the phone that just used the previous code, still shown while the next one loads. */
  | { status: "loading"; requestedAt: number; paired?: string | null }
  | {
      status: "ready";
      url: string;
      qrSvg: string;
      /** The same code as 6 digits, to type into the app. */
      pin: string;
      expiresAt: number;
      /** False when the computer has no network address phones could use. */
      onNetwork: boolean;
      firewall: FirewallStatus | null;
      paired: string | null;
    }
  | { status: "failed"; message: string };

/**
 * The core and this page speak different protocol versions. `core_newer`:
 * this page is a stale copy (a reload fetches the new one). `core_older`: the
 * app was updated but the old core is still running and must be restarted.
 */
export type ProtocolMismatch = "core_newer" | "core_older";

/** Compares the core's protocol version (from `welcome`) with this page's. */
export function protocolMismatch(core: unknown, page: number = PROTOCOL_VERSION): ProtocolMismatch | null {
  if (core === page) return null;
  // A newer core always sends a number; anything else is an old or broken core.
  return typeof core === "number" && core > page ? "core_newer" : "core_older";
}

/** Everything `applyEvent` reads and writes. */
export interface CoreState {
  serverName: string | null;
  /** Set from `welcome` when the core speaks another protocol version. */
  mismatch: ProtocolMismatch | null;
  /** True once the first `snapshot` arrived on this page. */
  hasSnapshot: boolean;
  devices: Device[];
  streams: Stream[];
  routes: SavedRoute[];
  fallbackDeviceId: DeviceId | null;
  toasts: Toast[];
  nextToastId: number;
  pairing: PairingState;
  /** Devices asking to pair, oldest first; any paired screen may answer. */
  pairRequests: PairRequest[];
}

export interface PairRequest {
  id: string;
  name: string;
  address: string;
  expiresAt: number;
}

/** How many toasts can be on screen at once; older ones are dropped. */
export const MAX_TOASTS = 4;

export const initialCoreState: CoreState = {
  serverName: null,
  mismatch: null,
  hasSnapshot: false,
  devices: [],
  streams: [],
  routes: [],
  fallbackDeviceId: null,
  toasts: [],
  nextToastId: 1,
  pairing: { status: "closed" },
  pairRequests: [],
};

// ----------------------------------------------------------------------
// Pure helpers
// ----------------------------------------------------------------------

/** Replaces the item with the same id in place, or appends it, keeping order stable. */
function upsert<T extends { id: string }>(list: T[], item: T): T[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i === -1) return [...list, item];
  const next = list.slice();
  next[i] = item;
  return next;
}

/** Applies `patch` to the item with `id`; returns the same array if it is missing. */
function patch<T extends { id: string }>(list: T[], id: string, fn: (item: T) => T): T[] {
  const i = list.findIndex((x) => x.id === id);
  if (i === -1) return list;
  const next = list.slice();
  next[i] = fn(list[i] as T);
  return next;
}

/**
 * Adds a toast. A toast identical to one already on screen is dropped, so a
 * burst of the same failure (a volume drag while offline sends ~16 commands a
 * second) shows once instead of flooding the stack.
 */
export function addToast(state: CoreState, level: NoticeLevel, text: string, now: number): CoreState {
  if (state.toasts.some((t) => t.level === level && t.text === text)) return state;
  const toast: Toast = { id: state.nextToastId, level, text, createdAt: now };
  return {
    ...state,
    toasts: [...state.toasts, toast].slice(-MAX_TOASTS),
    nextToastId: state.nextToastId + 1,
  };
}

export function removeToast(state: CoreState, id: number): CoreState {
  if (!state.toasts.some((t) => t.id === id)) return state;
  return { ...state, toasts: state.toasts.filter((t) => t.id !== id) };
}

/**
 * Folds one core event into the state. Pure: returns the same object when the
 * event changes nothing. `now` timestamps toasts and the pairing expiry.
 */
export function applyEvent(state: CoreState, event: Event, now: number = Date.now()): CoreState {
  switch (event.type) {
    case "welcome":
      return { ...state, serverName: event.server_name, mismatch: protocolMismatch(event.protocol_version) };

    case "snapshot":
      return {
        ...state,
        hasSnapshot: true,
        devices: event.devices,
        streams: event.streams,
        routes: event.routes,
        fallbackDeviceId: event.fallback_device_id,
      };

    case "device_connected":
      return { ...state, devices: upsert(state.devices, { ...event.device, connected: true }) };

    case "device_disconnected": {
      const devices = patch(state.devices, event.device_id, (d) => ({
        ...d,
        connected: false,
        is_default: false,
      }));
      return devices === state.devices ? state : { ...state, devices };
    }

    case "device_changed":
      return { ...state, devices: upsert(state.devices, event.device) };

    case "stream_started":
    case "stream_changed":
      return { ...state, streams: upsert(state.streams, event.stream) };

    case "stream_ended": {
      if (!state.streams.some((s) => s.id === event.stream_id)) return state;
      return { ...state, streams: state.streams.filter((s) => s.id !== event.stream_id) };
    }

    case "route_changed": {
      const streams = patch(state.streams, event.stream_id, (s) => ({
        ...s,
        device_ids: event.device_ids,
        volume: event.volume,
      }));
      return streams === state.streams ? state : { ...state, streams };
    }

    case "track_changed": {
      const streams = patch(state.streams, event.stream_id, (s) => ({ ...s, media: event.media }));
      return streams === state.streams ? state : { ...state, streams };
    }

    case "volume_changed": {
      const { target, level, muted } = event;
      if ("stream" in target) {
        const streams = patch(state.streams, target.stream, (s) => ({ ...s, volume: level, muted }));
        return streams === state.streams ? state : { ...state, streams };
      }
      const devices = patch(state.devices, target.device, (d) => ({ ...d, volume: level, muted }));
      return devices === state.devices ? state : { ...state, devices };
    }

    case "routes_changed":
      return { ...state, routes: event.routes };

    case "fallback_changed":
      return { ...state, fallbackDeviceId: event.device_id };

    case "notice":
      return addToast(state, event.level, event.text, now);

    case "pairing":
      // Only answers our own request; if the user closed the sheet while it
      // was loading, don't pop it back open.
      if (state.pairing.status === "closed") return state;
      return {
        ...state,
        pairing: {
          status: "ready",
          url: event.url,
          qrSvg: event.qr_svg,
          pin: event.pin,
          expiresAt: now + event.expires_in_secs * 1000,
          onNetwork: event.on_network,
          firewall: event.firewall,
          paired: "paired" in state.pairing ? (state.pairing.paired ?? null) : null,
        },
      };

    case "pair_request":
      return {
        ...state,
        pairRequests: upsert(state.pairRequests, {
          id: event.id,
          name: event.name,
          address: event.address,
          expiresAt: now + event.expires_in_secs * 1000,
        }),
      };

    case "pair_request_closed":
      return { ...state, pairRequests: state.pairRequests.filter((r) => r.id !== event.id) };

    case "client_paired":
      // With the pairing sheet open it shows the name (and lib/client fetches
      // a fresh code for the next phone); otherwise a toast says so.
      if (state.pairing.status === "ready" || state.pairing.status === "loading") {
        return { ...state, pairing: { ...state.pairing, paired: event.name } };
      }
      return addToast(state, "info", `${event.name} is paired.`, now);

    case "ack":
      // Settled by the connection's promise.
      return state;

    case "levels":
      // Handled by lib/levels (the VU needles), outside the store.
      return state;

    case "error":
      // Errors for tagged commands reject that command's promise and the
      // caller shows them. Untagged errors have nobody waiting, so toast.
      if (event.req_id !== null) return state;
      if (state.pairing.status === "loading") {
        return { ...state, pairing: { status: "failed", message: event.message } };
      }
      return addToast(state, "error", event.message, now);

    default: {
      const unhandled: never = event;
      void unhandled;
      return state;
    }
  }
}

// ----------------------------------------------------------------------
// Zustand store
// ----------------------------------------------------------------------

export interface AppState extends CoreState {
  status: ConnectionStatus;
  /** Set while the page is exchanging a `/pair?code=` for a token. */
  pairingIn:
    | { phase: "idle" }
    | { phase: "working" }
    /** Asked the computer; waiting for someone to press Allow there. */
    | { phase: "waiting"; expiresAt: number }
    | { phase: "failed"; message: string };
  /** Just paired in a phone's browser: offer to put Boom Box on the home screen. */
  getApp: boolean;
  /** The stream whose device picker is open, if any. */
  pickerStreamId: StreamId | null;

  dispatch: (event: Event) => void;
  setStatus: (status: ConnectionStatus) => void;
  toast: (level: NoticeLevel, text: string) => void;
  dismissToast: (id: number) => void;
  setPairing: (pairing: PairingState) => void;
  setPairingIn: (p: AppState["pairingIn"]) => void;
  setGetApp: (open: boolean) => void;
  openPicker: (streamId: StreamId) => void;
  closePicker: () => void;
  /** Forget everything from the core (e.g. after the token was rejected). */
  resetCore: () => void;
}

export const useApp = create<AppState>()((set) => ({
  ...initialCoreState,
  status: "connecting",
  pairingIn: { phase: "idle" },
  getApp: false,
  pickerStreamId: null,

  dispatch: (event) =>
    set((s) => {
      const next = applyEvent(s, event);
      if (next === s) return s;
      // Close the device picker if its stream went away.
      const picker =
        s.pickerStreamId && !next.streams.some((x) => x.id === s.pickerStreamId) ? null : s.pickerStreamId;
      return { ...next, pickerStreamId: picker };
    }),
  setStatus: (status) => set({ status }),
  toast: (level, text) => set((s) => addToast(s, level, text, Date.now())),
  dismissToast: (id) => set((s) => removeToast(s, id)),
  setPairing: (pairing) => set({ pairing }),
  setPairingIn: (pairingIn) => set({ pairingIn }),
  setGetApp: (getApp) => set({ getApp }),
  openPicker: (pickerStreamId) => set({ pickerStreamId }),
  closePicker: () => set({ pickerStreamId: null }),
  resetCore: () => set({ ...initialCoreState, pickerStreamId: null }),
}));
