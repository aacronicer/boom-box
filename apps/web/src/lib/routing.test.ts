// SPDX-License-Identifier: Apache-2.0
import type { Device, SavedRoute, Stream } from "@boombox/protocol";
import { describe, expect, test } from "bun:test";

import {
  allConnectedState,
  alsoOn,
  alsoOnLabel,
  chipName,
  initialSelection,
  pickerDevices,
  primaryLabel,
  routeTargets,
  shortDeviceName,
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
  ...over,
});

const stream = (over: Partial<Stream> = {}): Stream => ({
  id: "1",
  app_id: "spotify",
  app_name: "Spotify",
  title: null,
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
  test("lists connected devices first, then offline, keeping order", () => {
    expect(pickerDevices(devices).map((d) => d.id)).toEqual(["a", "b", "d", "c"]);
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
