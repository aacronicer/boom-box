// SPDX-License-Identifier: Apache-2.0
import type { Device, SavedRoute, Stream } from "@boombox/protocol";
import { describe, expect, test } from "bun:test";

import {
  adapterOf,
  allConnectedState,
  alsoOn,
  alsoOnLabel,
  bluetoothAdapters,
  chipName,
  initialSelection,
  routesAlone,
  siblingCount,
  streamNoun,
  joinNames,
  pickerDevices,
  pickerWarnings,
  primaryLabel,
  routeTargets,
  shortDeviceName,
  showBluetoothAdapters,
  streamChips,
  summarize,
  toggleAllConnected,
  toggleOne,
} from "./routing";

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

const stream = (over: Partial<Stream> = {}): Stream => ({
  id: "1",
  app_id: "spotify",
  app_name: "Spotify",
  title: null,
  pinned: false,
  icon: null,
  device_ids: ["a"],
  volume: 80,
  muted: false,
  media: null,
  ...over,
});

const route = (device_ids: string[]): SavedRoute => ({ app_id: "spotify", app_name: "Spotify", device_ids, volume: null });

// a, b connected; c offline; d connected.
const devices = [device("a"), device("c", { connected: false }), device("b"), device("d")];

describe("pickerDevices", () => {
  test("lists only connected devices by default, keeping order", () => {
    expect(pickerDevices(devices).map((d) => d.id)).toEqual(["a", "b", "d"]);
  });
  test("keeps offline devices the app's route still includes, after the connected ones", () => {
    expect(pickerDevices(devices, ["c", "zzz"]).map((d) => d.id)).toEqual(["a", "b", "d", "c"]);
  });
});

describe("initialSelection", () => {
  test("prefers the app's saved route", () => {
    expect(initialSelection(stream(), [route(["b", "c"])], devices)).toEqual(["b", "c"]);
  });

  test("falls back to where the stream plays now", () => {
    expect(initialSelection(stream({ device_ids: ["a", "d"] }), [], devices)).toEqual(["a", "d"]);
  });

  test("ignores other apps' routes", () => {
    const other: SavedRoute = { ...route(["b"]), app_id: "firefox" };
    expect(initialSelection(stream(), [other], devices)).toEqual(["a"]);
  });

  test("is empty for an unlinked stream with no route", () => {
    expect(initialSelection(stream({ device_ids: [] }), [], devices)).toEqual([]);
  });

  test("drops unknown ids and duplicates", () => {
    expect(initialSelection(stream({ device_ids: ["a", "zz", "a"] }), [], devices)).toEqual(["a"]);
  });
});

describe("All devices toggle", () => {
  test("reports none, some and all of the connected devices", () => {
    expect(allConnectedState(new Set(), devices)).toBe("none");
    expect(allConnectedState(new Set(["c"]), devices)).toBe("none");
    expect(allConnectedState(new Set(["a"]), devices)).toBe("some");
    expect(allConnectedState(new Set(["a", "b", "d"]), devices)).toBe("all");
  });

  test("is never 'all' without connected devices", () => {
    expect(allConnectedState(new Set(["c"]), [device("c", { connected: false })])).toBe("none");
  });

  test("checks every connected device, keeping checked offline ones", () => {
    const next = toggleAllConnected(new Set(["c"]), devices);
    expect([...next].sort()).toEqual(["a", "b", "c", "d"]);
  });

  test("from 'some' it checks the rest", () => {
    expect([...toggleAllConnected(new Set(["b"]), devices)].sort()).toEqual(["a", "b", "d"]);
  });

  test("from 'all' it unchecks connected devices only", () => {
    expect([...toggleAllConnected(new Set(["a", "b", "c", "d"]), devices)]).toEqual(["c"]);
  });

  test("does not mutate its input", () => {
    const sel = new Set(["a"]);
    toggleAllConnected(sel, devices);
    toggleOne(sel, "b");
    expect([...sel]).toEqual(["a"]);
  });
});

test("toggleOne flips one device", () => {
  expect([...toggleOne(new Set(["a"]), "b")]).toEqual(["a", "b"]);
  expect([...toggleOne(new Set(["a", "b"]), "a")]).toEqual(["b"]);
});

test("primaryLabel", () => {
  expect(primaryLabel(0)).toBe("Pick a device");
  expect(primaryLabel(1)).toBe("Play here");
  expect(primaryLabel(3)).toBe("Play on 3 devices");
});

test("shortDeviceName drops PipeWire profile suffixes", () => {
  expect(shortDeviceName("Built-in Audio Analog Stereo")).toBe("Built-in Audio");
  expect(shortDeviceName("HDA NVidia Digital Stereo (HDMI 2)")).toBe("HDA NVidia");
  expect(shortDeviceName("Boult Audio Airbass")).toBe("Boult Audio Airbass");
  expect(shortDeviceName("Stereo")).toBe("Stereo");
});

describe("chipName", () => {
  test("uses the short name when it is unambiguous", () => {
    const named = [device("a", { name: "Built-in Audio Analog Stereo" }), device("b", { name: "JBL Flip 6" })];
    expect(chipName("a", named)).toBe("Built-in Audio");
    expect(chipName("b", named)).toBe("JBL Flip 6");
  });

  test("keeps the full name when two devices would shorten to the same thing", () => {
    const named = [
      device("h2", { name: "HDA NVidia Digital Stereo (HDMI 2)" }),
      device("h3", { name: "HDA NVidia Digital Stereo (HDMI 3)" }),
    ];
    expect(chipName("h2", named)).toBe("HDA NVidia Digital Stereo (HDMI 2)");
    expect(chipName("h3", named)).toBe("HDA NVidia Digital Stereo (HDMI 3)");
  });

  test("an unknown device shows its id", () => {
    expect(chipName("zz", devices)).toBe("zz");
  });
});

describe("streamChips", () => {
  test("one chip per current device", () => {
    const chips = streamChips(stream({ device_ids: ["a", "b"] }), undefined, devices);
    expect(chips.map((c) => [c.id, c.offline, c.playing])).toEqual([
      ["a", false, true],
      ["b", false, true],
    ]);
  });

  test("adds the saved route's offline devices as waiting chips", () => {
    const chips = streamChips(stream({ device_ids: ["a"] }), route(["a", "b", "c"]), devices);
    // b is connected but not on the stream yet (the core is moving it): no chip.
    expect(chips.map((c) => [c.id, c.offline, c.playing])).toEqual([
      ["a", false, true],
      ["c", true, false],
    ]);
  });

  test("an unlinked stream with no offline route devices has no chips", () => {
    expect(streamChips(stream({ device_ids: [] }), route(["a"]), devices)).toEqual([]);
  });

  test("a current device that went offline is marked offline", () => {
    const [chip] = streamChips(stream({ device_ids: ["c"] }), undefined, devices);
    expect(chip).toMatchObject({ id: "c", offline: true, playing: true });
  });
});

test("summarize shows two and counts the rest", () => {
  expect(summarize([1])).toEqual({ shown: [1], more: 0 });
  expect(summarize([1, 2])).toEqual({ shown: [1, 2], more: 0 });
  expect(summarize([1, 2, 3])).toEqual({ shown: [1, 2], more: 1 });
  expect(summarize([1, 2, 3, 4, 5])).toEqual({ shown: [1, 2], more: 3 });
});

describe("also on", () => {
  test("names the other devices of a group", () => {
    const named = [device("a", { name: "Speakers Analog Stereo" }), device("b", { name: "JBL" })];
    expect(alsoOn(stream({ device_ids: ["a", "b"] }), "a", named)).toEqual(["JBL"]);
    expect(alsoOn(stream({ device_ids: ["a", "b"] }), "b", named)).toEqual(["Speakers"]);
    expect(alsoOn(stream({ device_ids: ["a"] }), "a", named)).toEqual([]);
  });

  test("labels", () => {
    expect(alsoOnLabel([])).toBeNull();
    expect(alsoOnLabel(["JBL"])).toBe("also on JBL");
    expect(alsoOnLabel(["JBL", "TV"])).toBe("also on 2 more");
  });
});

test("routeTargets resolves names and offline state", () => {
  expect(routeTargets(route(["a", "c", "zz"]), devices)).toEqual([
    { id: "a", device: devices[0], name: "A", offline: false },
    { id: "c", device: devices[1], name: "C", offline: true },
    { id: "zz", device: undefined, name: "zz", offline: true },
  ]);
});

describe("bluetooth adapters", () => {
  const bt = (id: string, adapter: string | null, over: Partial<Device> = {}) =>
    device(id, { kind: "bluetooth", bluetooth_adapter: adapter, ...over });

  test("adapterOf reads Bluetooth devices only", () => {
    expect(adapterOf(bt("a", "hci0"))).toBe("hci0");
    expect(adapterOf(bt("a", null))).toBeNull();
    expect(adapterOf(bt("a", ""))).toBeNull();
    expect(adapterOf(device("w", { kind: "wired", bluetooth_adapter: "hci0" }))).toBeNull();
  });

  test("adapterOf survives a v2 core that doesn't send the field", () => {
    const old = { ...bt("a", null) } as Partial<Device>;
    delete old.bluetooth_adapter;
    expect(adapterOf(old as Device)).toBeNull();
  });

  test("distinct adapters, in order", () => {
    const list = [bt("a", "hci1"), bt("b", "hci0"), bt("c", "hci1"), device("w", { kind: "wired" })];
    expect(bluetoothAdapters(list)).toEqual(["hci1", "hci0"]);
  });

  test("adapters are named only on machines with more than one radio", () => {
    expect(showBluetoothAdapters([bt("a", "hci0"), bt("b", "hci0")])).toBe(false);
    expect(showBluetoothAdapters([bt("a", "hci0")])).toBe(false);
    expect(showBluetoothAdapters([])).toBe(false);
    expect(showBluetoothAdapters([bt("a", "hci0"), bt("b", "hci1", { connected: false })])).toBe(true);
  });
});

describe("joinNames", () => {
  test("lists names in plain English", () => {
    expect(joinNames([])).toBe("");
    expect(joinNames(["A"])).toBe("A");
    expect(joinNames(["A", "B"])).toBe("A and B");
    expect(joinNames(["A", "B", "C"])).toBe("A, B and C");
  });
});

describe("pickerWarnings", () => {
  const jbl = device("jbl", { name: "JBL", bluetooth_adapter: "hci0", latency_ms: 150 });
  const boult = device("boult", { name: "Boult", bluetooth_adapter: "hci0", latency_ms: 160 });
  const sony = device("sony", { name: "Sony", bluetooth_adapter: "hci0", latency_ms: 140 });
  const dongle = device("dongle", { name: "Dongle Buds", bluetooth_adapter: "hci1", latency_ms: 150 });
  const speakers = device("spk", { name: "Speakers", kind: "wired", latency_ms: 20 });
  const living = device("living", { name: "Living Room", kind: "network", latency_ms: 2000 });
  const kinds = (ws: { kind: string }[]) => ws.map((w) => w.kind);

  test("nothing for a single device or none", () => {
    expect(pickerWarnings([jbl, boult, living], [])).toEqual([]);
    expect(pickerWarnings([jbl, boult, living], ["jbl"])).toEqual([]);
    expect(pickerWarnings([jbl, boult, living], ["living"])).toEqual([]);
  });

  test("two Bluetooth devices on one radio are named", () => {
    const w = pickerWarnings([jbl, boult, speakers], ["jbl", "boult"]);
    expect(w).toEqual([
      {
        kind: "shared_radio",
        key: "radio:hci0",
        text: "JBL and Boult share one Bluetooth radio and may stutter. A second USB Bluetooth adapter fixes this.",
      },
    ]);
  });

  test("names follow the device list order, and use short chip names", () => {
    const flip = device("flip", { name: "JBL Flip 6 Analog Stereo", bluetooth_adapter: "hci0" });
    const w = pickerWarnings([boult, flip], new Set(["flip", "boult"]));
    expect(w[0]?.text.startsWith("Boult and JBL Flip 6 share")).toBe(true);
  });

  test("three or more are counted", () => {
    const w = pickerWarnings([jbl, boult, sony], ["jbl", "boult", "sony"]);
    expect(w).toHaveLength(1);
    expect(w[0]?.text).toBe(
      "These 3 Bluetooth devices share one radio and may stutter. A second USB Bluetooth adapter fixes this.",
    );
  });

  test("devices on different radios are fine", () => {
    expect(pickerWarnings([jbl, dongle], ["jbl", "dongle"])).toEqual([]);
  });

  test("with a second radio the pick leaves free, the fix is to pair with it", () => {
    const w = pickerWarnings([jbl, boult, dongle], ["jbl", "boult"]);
    expect(w[0]?.text).toBe(
      "JBL and Boult share one Bluetooth radio and may stutter. Pairing one of them with another of your Bluetooth adapters fixes this.",
    );
    // An offline device is enough to know the second radio exists.
    const away = { ...dongle, connected: false };
    expect(pickerWarnings([jbl, boult, away], ["jbl", "boult"])[0]?.text).toContain("another of your Bluetooth adapters fixes");
  });

  test("moving one of three to a free radio only helps", () => {
    const w = pickerWarnings([jbl, boult, sony, dongle], ["jbl", "boult", "sony"]);
    expect(w[0]?.text).toBe(
      "These 3 Bluetooth devices share one radio and may stutter. Pairing some of them with another of your Bluetooth adapters helps.",
    );
  });

  test("a second radio already in use by the pick is no fix: suggest another adapter", () => {
    // Moving JBL or Boult onto hci1 would just crowd the dongle's radio instead.
    const w = pickerWarnings([jbl, boult, dongle], ["jbl", "boult", "dongle"]);
    expect(w[0]?.text).toBe(
      "JBL and Boult share one Bluetooth radio and may stutter. Another USB Bluetooth adapter fixes this.",
    );
  });

  test("one warning per crowded radio", () => {
    const dongle2 = device("dongle2", { name: "Pods", bluetooth_adapter: "hci1" });
    const w = pickerWarnings([jbl, boult, dongle, dongle2], ["jbl", "boult", "dongle", "dongle2"]);
    expect(w.map((x) => x.key)).toEqual(["radio:hci0", "radio:hci1"]);
    // Both radios are busy, so neither warning suggests moving to the other one.
    for (const x of w) expect(x.text.endsWith("Another USB Bluetooth adapter fixes this.")).toBe(true);
  });

  test("only connected, checked Bluetooth devices count toward the radio", () => {
    const off = { ...boult, connected: false };
    expect(pickerWarnings([jbl, off], ["jbl", "boult"])).toEqual([]);
    expect(pickerWarnings([jbl, boult, sony], ["jbl", "spk"])).toEqual([]);
    const notBt = device("hdmi", { kind: "hdmi", bluetooth_adapter: "hci0" });
    expect(pickerWarnings([jbl, notBt], ["jbl", "hdmi"])).toEqual([]);
    const unknown = device("x", { bluetooth_adapter: null });
    const unknown2 = device("y", { bluetooth_adapter: null });
    expect(pickerWarnings([unknown, unknown2], ["x", "y"])).toEqual([]);
  });

  test("a slow member is called out", () => {
    const w = pickerWarnings([speakers, living], ["spk", "living"]);
    expect(w).toEqual([
      {
        kind: "slow_member",
        key: "slow:living",
        text: "Living Room plays about 2 s behind, so the others wait for it. Fine for music, not for video.",
      },
    ]);
  });

  test("the slowest is named, with its rounded delay", () => {
    const kitchen = device("kitchen", { name: "Kitchen", kind: "network", latency_ms: 700 });
    const w = pickerWarnings([speakers, kitchen], ["spk", "kitchen"]);
    expect(w[0]?.text).toBe("Kitchen plays about 0.7 s behind, so the others wait for it. Fine for music, not for video.");
    const w2 = pickerWarnings([speakers, kitchen, living], ["spk", "kitchen", "living"]);
    expect(w2[0]?.text.startsWith("Living Room plays about 2 s behind")).toBe(true);
  });

  test("a gap under 500 ms is not worth a warning", () => {
    const a = device("a", { kind: "network", latency_ms: 1800 });
    const b = device("b", { kind: "network", latency_ms: 2000 });
    expect(pickerWarnings([a, b], ["a", "b"])).toEqual([]);
    const c = device("c", { kind: "wired", latency_ms: 20 });
    const d = device("d", { kind: "network", latency_ms: 519 });
    expect(pickerWarnings([c, d], ["c", "d"])).toEqual([]);
    const e = device("e", { kind: "network", latency_ms: 520 });
    expect(kinds(pickerWarnings([c, e], ["c", "e"]))).toEqual(["slow_member"]);
  });

  test("unknown delays count as none", () => {
    const unknown = device("u", { kind: "wired", latency_ms: null });
    expect(kinds(pickerWarnings([unknown, living], ["u", "living"]))).toEqual(["slow_member"]);
    const old = { ...device("o", { kind: "wired" }) } as Partial<Device>;
    delete old.latency_ms;
    expect(kinds(pickerWarnings([old as Device, living], ["o", "living"]))).toEqual(["slow_member"]);
    const u2 = device("u2", { latency_ms: null });
    expect(pickerWarnings([unknown, u2], ["u", "u2"])).toEqual([]);
  });

  test("checked offline devices still count toward the delay", () => {
    const offline = { ...living, connected: false };
    expect(kinds(pickerWarnings([speakers, offline], ["spk", "living"]))).toEqual(["slow_member"]);
  });

  test("ids the list doesn't have are ignored", () => {
    expect(pickerWarnings([speakers], ["spk", "ghost"])).toEqual([]);
  });

  test("both warnings at once: radio first", () => {
    const w = pickerWarnings([jbl, boult, living], ["jbl", "boult", "living"]);
    expect(kinds(w)).toEqual(["shared_radio", "slow_member"]);
  });
});

test("several streams of one app route alone; browser streams are tabs", () => {
  const a = stream({ id: "1", app_id: "firefox" });
  const b = stream({ id: "2", app_id: "firefox" });
  const c = stream({ id: "3", app_id: "spotify" });
  expect(siblingCount([a, b, c], a)).toBe(2);
  expect(routesAlone([a, b, c], a)).toBe(true);
  expect(routesAlone([a, b, c], c)).toBe(false);
  expect(streamNoun("firefox")).toBe("tab");
  expect(streamNoun("google-chrome")).toBe("tab");
  expect(streamNoun("steam_app_1091500")).toBe("stream");
});

test("a pinned tab's picker starts from where it plays", () => {
  const devs = [device("a"), device("b")];
  const routes = [{ app_id: "firefox", app_name: "Firefox", device_ids: ["b"], volume: null }];
  expect(initialSelection(stream({ app_id: "firefox", device_ids: ["a"] }), routes, devs)).toEqual(["b"]);
  expect(initialSelection(stream({ app_id: "firefox", device_ids: ["a"], pinned: true }), routes, devs)).toEqual(["a"]);
});
