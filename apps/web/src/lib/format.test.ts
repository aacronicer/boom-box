// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";

import { deviceMeta, formatSeconds, kindLabel, latencyLabel, latencyReadout } from "./format";

describe("kindLabel", () => {
  test("known kinds", () => {
    expect(kindLabel("bluetooth")).toBe("Bluetooth");
    expect(kindLabel("network")).toBe("Wi-Fi");
    expect(kindLabel("other")).toBe("Speaker");
  });

  test("kinds from a newer core fall back to Speaker", () => {
    expect(kindLabel("satellite")).toBe("Speaker");
    expect(kindLabel("toString")).toBe("Speaker");
    expect(kindLabel("")).toBe("Speaker");
  });
});

describe("formatSeconds", () => {
  test("tenths under a second", () => {
    expect(formatSeconds(500)).toBe("0.5 s");
    expect(formatSeconds(700)).toBe("0.7 s");
    expect(formatSeconds(740)).toBe("0.7 s");
    expect(formatSeconds(760)).toBe("0.8 s");
    expect(formatSeconds(940)).toBe("0.9 s");
  });

  test("halves up to 10 s", () => {
    expect(formatSeconds(950)).toBe("1 s");
    expect(formatSeconds(1000)).toBe("1 s");
    expect(formatSeconds(1200)).toBe("1 s");
    expect(formatSeconds(1300)).toBe("1.5 s");
    expect(formatSeconds(1800)).toBe("2 s");
    expect(formatSeconds(2000)).toBe("2 s");
    expect(formatSeconds(2600)).toBe("2.5 s");
  });

  test("whole seconds past 10 s", () => {
    expect(formatSeconds(12_400)).toBe("12 s");
  });

  test("never negative", () => {
    expect(formatSeconds(-5)).toBe("0 s");
  });
});

describe("latencyLabel", () => {
  test("notable delays only", () => {
    expect(latencyLabel(null)).toBeNull();
    expect(latencyLabel(undefined)).toBeNull();
    expect(latencyLabel(150)).toBeNull();
    expect(latencyLabel(499)).toBeNull();
    expect(latencyLabel(500)).toBe("~0.5 s behind");
    expect(latencyLabel(1800)).toBe("~2 s behind");
    expect(latencyLabel(Number.NaN)).toBeNull();
  });
});

describe("deviceMeta", () => {
  const dev = (kind: string, latency_ms: number | null, connected = true) => ({ kind, latency_ms, connected });
  test("reads like a faceplate", () => {
    expect(deviceMeta(dev("bluetooth", 145.2), "hci0")).toBe("BT · HCI0 · 145 MS");
    expect(deviceMeta(dev("wired", 21), null)).toBe("WIRED · 21 MS");
    expect(deviceMeta(dev("network", 1800), null)).toBe("WI-FI · ~2 S");
    expect(deviceMeta(dev("usb", null), null)).toBe("USB");
  });
  test("offline devices say so and drop the stale delay", () => {
    expect(deviceMeta(dev("network", 1800, false), null)).toBe("OFFLINE · WI-FI");
  });
  test("unknown kinds from a newer core read as SPEAKER", () => {
    expect(deviceMeta(dev("satellite", null), null)).toBe("SPEAKER");
  });
});

describe("latencyReadout", () => {
  test("ms below a second, seconds above", () => {
    expect(latencyReadout(null)).toBeNull();
    expect(latencyReadout(Number.NaN)).toBeNull();
    expect(latencyReadout(-5)).toBeNull();
    expect(latencyReadout(0)).toBe("0 ms");
    expect(latencyReadout(999)).toBe("999 ms");
    expect(latencyReadout(1300)).toBe("~1.5 s");
  });
});
