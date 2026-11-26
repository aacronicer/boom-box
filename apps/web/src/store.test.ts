// SPDX-License-Identifier: Apache-2.0
import type { Device, Event, MediaInfo, SavedRoute, Stream } from "@boombox/protocol";
import { PROTOCOL_VERSION } from "@boombox/protocol";
import { describe, expect, test } from "bun:test";

import {
  type CoreState,
  MAX_TOASTS,
  addToast,
  applyEvent,
  initialCoreState,
  protocolMismatch,
  removeToast,
  useApp,
} from "./store";

const device = (id: string, over: Partial<Device> = {}): Device => ({
  id,
  name: id.toUpperCase(),
  kind: "bluetooth",
  connected: true,
  is_default: false,
  volume: 50,
  muted: false,
  bluetooth_adapter: null,
  latency_ms: null,
  ...over,
});

const media: MediaInfo = {
  title: "Song",
  artist: "Band",
  album: null,
  artwork_url: null,
  state: "playing",
  can_play: true,
  can_pause: true,
  can_next: true,
  can_previous: false,
};

const stream = (id: string, over: Partial<Stream> = {}): Stream => ({
  id,
  app_id: `app${id}`,
  app_name: `App ${id}`,
  title: null,
  pinned: false,
  icon: null,
  device_ids: ["a"],
  volume: 80,
  muted: false,
  media: null,
  ...over,
});

const route: SavedRoute = { app_id: "app1", app_name: "App 1", device_ids: ["b"], volume: null };
const groupRoute: SavedRoute = { app_id: "app2", app_name: "App 2", device_ids: ["a", "b", "c"], volume: 60 };

function base(): CoreState {
  return applyEvent(initialCoreState, {
    type: "snapshot",
    devices: [device("a", { is_default: true }), device("b"), device("c", { connected: false })],
    streams: [stream("1"), stream("2", { device_ids: ["b"] })],
    routes: [],
    fallback_device_id: null,
  });
}

const ids = (list: { id: string }[]) => list.map((x) => x.id);

describe("applyEvent", () => {
  test("welcome stores the server name", () => {
    const s = applyEvent(initialCoreState, { type: "welcome", server_name: "desk", protocol_version: PROTOCOL_VERSION });
    expect(s.serverName).toBe("desk");
    expect(s.mismatch).toBeNull();
  });

  test("welcome from an older core asks for a restart", () => {
    const s = applyEvent(initialCoreState, { type: "welcome", server_name: "desk", protocol_version: PROTOCOL_VERSION - 1 });
    expect(s.serverName).toBe("desk");
    expect(s.mismatch).toBe("core_older");
  });

  test("welcome from a newer core asks for a reload", () => {
    const s = applyEvent(initialCoreState, { type: "welcome", server_name: "desk", protocol_version: PROTOCOL_VERSION + 1 });
    expect(s.mismatch).toBe("core_newer");
  });

  test("a matching welcome after a mismatch clears it (core restarted)", () => {
    const old = applyEvent(initialCoreState, { type: "welcome", server_name: "desk", protocol_version: 1 });
    const s = applyEvent(old, { type: "welcome", server_name: "desk", protocol_version: PROTOCOL_VERSION });
    expect(s.mismatch).toBeNull();
  });

  test("devices from another protocol version don't break the reducer", () => {
    const fromOld = { id: "x", name: "X", kind: "bluetooth", connected: true, is_default: false, volume: 5, muted: false };
    const fromNew = { ...device("y"), kind: "satellite", extra: { nested: true } };
    const s = applyEvent(base(), {
      type: "snapshot",
      devices: [fromOld, fromNew] as unknown as Device[],
      streams: [],
      routes: [],
      fallback_device_id: null,
    });
    expect(ids(s.devices)).toEqual(["x", "y"]);
    const next = applyEvent(s, { type: "device_changed", device: { ...fromNew, name: "Y2" } as unknown as Device });
    expect(next.devices[1]?.name).toBe("Y2");
  });

  test("unknown event types are ignored", () => {
    const s = base();
    expect(applyEvent(s, { type: "from_the_future", x: 1 } as unknown as Event)).toBe(s);
  });

  test("snapshot replaces everything and marks the state loaded", () => {
    const s = base();
    expect(s.hasSnapshot).toBe(true);
    expect(ids(s.devices)).toEqual(["a", "b", "c"]);
    expect(ids(s.streams)).toEqual(["1", "2"]);
    const again = applyEvent(s, {
      type: "snapshot",
      devices: [device("z")],
      streams: [],
      routes: [route],
      fallback_device_id: "z",
    });
    expect(ids(again.devices)).toEqual(["z"]);
    expect(again.streams).toEqual([]);
    expect(again.routes).toEqual([route]);
    expect(again.fallbackDeviceId).toBe("z");
  });

  test("device_connected appends a new device and updates a remembered one in place", () => {
    let s = applyEvent(base(), { type: "device_connected", device: device("d") });
    expect(ids(s.devices)).toEqual(["a", "b", "c", "d"]);
    s = applyEvent(s, { type: "device_connected", device: device("c", { connected: false, volume: 30 }) });
    expect(ids(s.devices)).toEqual(["a", "b", "c", "d"]);
    expect(s.devices[2]).toMatchObject({ id: "c", connected: true, volume: 30 });
  });

  test("device_disconnected keeps the device, offline and not default", () => {
    const s = applyEvent(base(), { type: "device_disconnected", device_id: "a" });
    expect(ids(s.devices)).toEqual(["a", "b", "c"]);
    expect(s.devices[0]).toMatchObject({ connected: false, is_default: false });
  });

  test("device_disconnected for an unknown device changes nothing", () => {
    const s = base();
    expect(applyEvent(s, { type: "device_disconnected", device_id: "nope" })).toBe(s);
  });

  test("device_changed replaces in place", () => {
    const s = applyEvent(base(), { type: "device_changed", device: device("b", { name: "JBL", is_default: true }) });
    expect(ids(s.devices)).toEqual(["a", "b", "c"]);
    expect(s.devices[1]).toMatchObject({ name: "JBL", is_default: true });
  });

  test("stream_started appends; stream_changed replaces in place", () => {
    let s = applyEvent(base(), { type: "stream_started", stream: stream("3") });
    expect(ids(s.streams)).toEqual(["1", "2", "3"]);
    s = applyEvent(s, { type: "stream_changed", stream: stream("1", { title: "Tab" }) });
    expect(ids(s.streams)).toEqual(["1", "2", "3"]);
    expect(s.streams[0]?.title).toBe("Tab");
  });

  test("stream_ended removes the stream; unknown ids are a no-op", () => {
    const s = applyEvent(base(), { type: "stream_ended", stream_id: "1" });
    expect(ids(s.streams)).toEqual(["2"]);
    expect(applyEvent(s, { type: "stream_ended", stream_id: "1" })).toBe(s);
  });

  test("route_changed moves the stream and sets its volume", () => {
    let s = applyEvent(base(), { type: "route_changed", stream_id: "1", device_ids: ["b"], volume: 42 });
    expect(s.streams[0]).toMatchObject({ device_ids: ["b"], volume: 42 });
    s = applyEvent(s, { type: "route_changed", stream_id: "1", device_ids: [], volume: 42 });
    expect(s.streams[0]?.device_ids).toEqual([]);
    expect(applyEvent(s, { type: "route_changed", stream_id: "x", device_ids: ["a"], volume: 1 })).toBe(s);
  });

  test("route_changed with a set puts the stream on every device of the group", () => {
    let s = applyEvent(base(), { type: "route_changed", stream_id: "1", device_ids: ["a", "b"], volume: 70 });
    expect(s.streams[0]).toMatchObject({ device_ids: ["a", "b"], volume: 70 });
    expect(s.streams.filter((x) => x.device_ids.includes("b")).map((x) => x.id)).toEqual(["1", "2"]);
    // One member drops: the core sends the remaining set.
    s = applyEvent(s, { type: "route_changed", stream_id: "1", device_ids: ["a"], volume: 70 });
    expect(s.streams[0]?.device_ids).toEqual(["a"]);
    expect(s.streams[1]?.device_ids).toEqual(["b"]);
  });

  test("track_changed sets and clears media", () => {
    let s = applyEvent(base(), { type: "track_changed", stream_id: "2", media });
    expect(s.streams[1]?.media).toEqual(media);
    s = applyEvent(s, { type: "track_changed", stream_id: "2", media: null });
    expect(s.streams[1]?.media).toBeNull();
  });

  test("volume_changed targets a stream", () => {
    const s = applyEvent(base(), { type: "volume_changed", target: { stream: "2" }, level: 10, muted: true });
    expect(s.streams[1]).toMatchObject({ volume: 10, muted: true });
    expect(s.devices[0]?.volume).toBe(50);
  });

  test("volume_changed targets a device", () => {
    const s = applyEvent(base(), { type: "volume_changed", target: { device: "b" }, level: 90, muted: false });
    expect(s.devices[1]).toMatchObject({ volume: 90, muted: false });
    expect(s.streams.every((x) => x.volume === 80)).toBe(true);
  });

  test("volume_changed for unknown targets is a no-op", () => {
    const s = base();
    expect(applyEvent(s, { type: "volume_changed", target: { device: "?" }, level: 1, muted: false })).toBe(s);
    expect(applyEvent(s, { type: "volume_changed", target: { stream: "?" }, level: 1, muted: false })).toBe(s);
  });

  test("routes_changed replaces the table", () => {
    const s = applyEvent(base(), { type: "routes_changed", routes: [route] });
    expect(s.routes).toEqual([route]);
  });

  test("routes_changed keeps multi-device routes, then drops forgotten ones", () => {
    let s = applyEvent(base(), { type: "routes_changed", routes: [route, groupRoute] });
    expect(s.routes.map((r) => r.device_ids)).toEqual([["b"], ["a", "b", "c"]]);
    s = applyEvent(s, { type: "routes_changed", routes: [groupRoute] });
    expect(s.routes).toEqual([groupRoute]);
    s = applyEvent(s, { type: "routes_changed", routes: [] });
    expect(s.routes).toEqual([]);
  });

  test("fallback_changed sets and clears the fallback", () => {
    let s = applyEvent(base(), { type: "fallback_changed", device_id: "b" });
    expect(s.fallbackDeviceId).toBe("b");
    s = applyEvent(s, { type: "fallback_changed", device_id: null });
    expect(s.fallbackDeviceId).toBeNull();
  });

  test("notice becomes a toast with an increasing id", () => {
    let s = applyEvent(base(), { type: "notice", level: "warning", text: "JBL disconnected." }, 1000);
    s = applyEvent(s, { type: "notice", level: "info", text: "Back." }, 2000);
    expect(s.toasts).toEqual([
      { id: 1, level: "warning", text: "JBL disconnected.", createdAt: 1000 },
      { id: 2, level: "info", text: "Back.", createdAt: 2000 },
    ]);
  });

  test("toasts are capped, oldest dropped first", () => {
    let s = base();
    for (let i = 0; i < MAX_TOASTS + 2; i++) s = addToast(s, "info", `t${i}`, i);
    expect(s.toasts.map((t) => t.text)).toEqual(
      Array.from({ length: MAX_TOASTS }, (_, i) => `t${i + 2}`),
    );
    const first = s.toasts[0];
    if (!first) throw new Error("expected a toast");
    expect(removeToast(s, first.id).toasts).toHaveLength(MAX_TOASTS - 1);
    expect(removeToast(s, 999)).toBe(s);
  });

  test("pairing opens the QR with an absolute expiry", () => {
    const s = applyEvent(
      { ...base(), pairing: { status: "loading", requestedAt: 0 } },
      {
        type: "pairing",
        url: "http://10.0.0.2:47800/pair?code=x",
        expires_in_secs: 300,
        qr_svg: "<svg/>",
        pin: "048213",
        on_network: true,
        firewall: { kind: "ufw", phones_allowed: null },
      },
      5_000,
    );
    expect(s.pairing).toEqual({
      status: "ready",
      url: "http://10.0.0.2:47800/pair?code=x",
      qrSvg: "<svg/>",
      pin: "048213",
      expiresAt: 305_000,
      onNetwork: true,
      firewall: { kind: "ufw", phones_allowed: null },
      paired: null,
    });
  });

  test("a phone pairing shows in the open sheet, and the name survives the next code", () => {
    const ready = applyEvent(
      { ...base(), pairing: { status: "loading", requestedAt: 0 } },
      { type: "pairing", url: "http://x/pair?code=1", expires_in_secs: 300, qr_svg: "<svg/>", pin: "048213", on_network: true, firewall: null },
      0,
    );
    const paired = applyEvent(ready, { type: "client_paired", name: "iPhone · Safari" }, 1);
    expect(paired.pairing.status === "ready" && paired.pairing.paired).toBe("iPhone · Safari");
    const next = applyEvent(
      { ...paired, pairing: { status: "loading", requestedAt: 2, paired: "iPhone · Safari" } },
      { type: "pairing", url: "http://x/pair?code=2", expires_in_secs: 300, qr_svg: "<svg/>", pin: "048213", on_network: true, firewall: null },
      3,
    );
    expect(next.pairing.status === "ready" && next.pairing.paired).toBe("iPhone · Safari");
  });

  test("pairing requests come and go", () => {
    let s = applyEvent(base(), { type: "pair_request", id: "r1", name: "iPhone · Home screen app", address: "192.168.1.20", expires_in_secs: 120 }, 1_000);
    expect(s.pairRequests).toEqual([{ id: "r1", name: "iPhone · Home screen app", address: "192.168.1.20", expiresAt: 121_000 }]);
    s = applyEvent(s, { type: "pair_request_closed", id: "r1" }, 2_000);
    expect(s.pairRequests).toEqual([]);
  });

  test("a phone pairing with the sheet closed is a toast", () => {
    const s = applyEvent(base(), { type: "client_paired", name: "Pixel 8 · Chrome" }, 1);
    expect(s.toasts.map((t) => t.text)).toEqual(["Pixel 8 · Chrome is paired."]);
  });

  test("a pairing answer after the sheet was closed is ignored", () => {
    const s = base();
    expect(
      applyEvent(s, {
        type: "pairing",
        url: "http://x/pair?code=y",
        expires_in_secs: 300,
        qr_svg: "<svg/>",
        pin: "048213",
        on_network: true,
        firewall: null,
      }),
    ).toBe(s);
  });

  test("an identical toast already on screen is not stacked again", () => {
    let s = addToast(base(), "error", "Not connected to Boom Box.", 1);
    const once = s;
    s = addToast(s, "error", "Not connected to Boom Box.", 2);
    expect(s).toBe(once);
    s = addToast(s, "warning", "Not connected to Boom Box.", 3);
    expect(s.toasts).toHaveLength(2);
    s = removeToast(s, 1);
    s = addToast(s, "error", "Not connected to Boom Box.", 4);
    expect(s.toasts.map((t) => t.level)).toEqual(["warning", "error"]);
  });

  test("ack changes nothing", () => {
    const s = base();
    expect(applyEvent(s, { type: "ack", req_id: 3 })).toBe(s);
  });

  test("error with a req_id is left to the caller", () => {
    const s = base();
    expect(applyEvent(s, { type: "error", req_id: 3, message: "nope" })).toBe(s);
  });

  test("error without a req_id becomes an error toast", () => {
    const s = applyEvent(base(), { type: "error", req_id: null, message: "bad frame" }, 7);
    expect(s.toasts).toEqual([{ id: 1, level: "error", text: "bad frame", createdAt: 7 }]);
  });

  test("untagged error while waiting for a pairing code fails the pairing", () => {
    const s = applyEvent({ ...base(), pairing: { status: "loading", requestedAt: 0 } }, {
      type: "error",
      req_id: null,
      message: "pairing disabled",
    });
    expect(s.pairing).toEqual({ status: "failed", message: "pairing disabled" });
    expect(s.toasts).toEqual([]);
  });

  test("does not mutate its input", () => {
    const s = base();
    const frozen = JSON.stringify(s);
    const events: Event[] = [
      { type: "device_disconnected", device_id: "a" },
      { type: "route_changed", stream_id: "1", device_ids: ["b", "c"], volume: 1 },
      { type: "volume_changed", target: { device: "a" }, level: 0, muted: true },
      { type: "track_changed", stream_id: "1", media },
      { type: "stream_ended", stream_id: "2" },
    ];
    for (const e of events) applyEvent(s, e);
    expect(JSON.stringify(s)).toBe(frozen);
  });
});

describe("device picker state", () => {
  test("opens for a stream and closes when that stream ends", () => {
    const { dispatch, openPicker, closePicker, resetCore } = useApp.getState();
    resetCore();
    dispatch({
      type: "snapshot",
      devices: [device("a")],
      streams: [stream("1"), stream("2")],
      routes: [],
      fallback_device_id: null,
    });
    openPicker("1");
    expect(useApp.getState().pickerStreamId).toBe("1");
    dispatch({ type: "stream_ended", stream_id: "2" });
    expect(useApp.getState().pickerStreamId).toBe("1");
    dispatch({ type: "stream_ended", stream_id: "1" });
    expect(useApp.getState().pickerStreamId).toBeNull();
    openPicker("x");
    closePicker();
    expect(useApp.getState().pickerStreamId).toBeNull();
    resetCore();
  });
});

describe("protocolMismatch", () => {
  test("same version is fine", () => {
    expect(protocolMismatch(3, 3)).toBeNull();
    expect(protocolMismatch(PROTOCOL_VERSION)).toBeNull();
  });

  test("older or newer core", () => {
    expect(protocolMismatch(2, 3)).toBe("core_older");
    expect(protocolMismatch(4, 3)).toBe("core_newer");
  });

  test("a missing or malformed version counts as an old core", () => {
    expect(protocolMismatch(undefined, 3)).toBe("core_older");
    expect(protocolMismatch("3", 3)).toBe("core_older");
    expect(protocolMismatch(null, 3)).toBe("core_older");
  });

  test("the store keeps the mismatch until the core is forgotten", () => {
    const { dispatch, resetCore } = useApp.getState();
    resetCore();
    dispatch({ type: "welcome", server_name: "desk", protocol_version: PROTOCOL_VERSION + 1 });
    expect(useApp.getState().mismatch).toBe("core_newer");
    dispatch({ type: "snapshot", devices: [], streams: [], routes: [], fallback_device_id: null });
    expect(useApp.getState().mismatch).toBe("core_newer");
    resetCore();
    expect(useApp.getState().mismatch).toBeNull();
  });
});
