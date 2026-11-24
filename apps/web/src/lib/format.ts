// SPDX-License-Identifier: Apache-2.0
// Display helpers shared by the cards.

import type { DeviceKind, Stream } from "@boombox/protocol";

/** The big line on a stream card: track title, else the stream's own title, else the app. */
export function streamTitle(stream: Stream): string {
  return stream.media?.title?.trim() || stream.title?.trim() || stream.app_name;
}

/** The second line: artist (and album), if the media session has them. */
export function streamSubtitle(stream: Stream): string | null {
  const media = stream.media;
  const parts = [media?.artist?.trim(), media?.album?.trim()].filter((p): p is string => !!p);
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** Only `http(s):` and `data:image/` artwork can be shown (a phone can't read `file://`). */
export function safeArtwork(url: string | null | undefined): string | null {
  if (!url) return null;
  if (/^https?:\/\//i.test(url) || /^data:image\//i.test(url)) return url;
  return null;
}

/** A stable hue per app, for the monogram tile when there is no artwork. */
export function appHue(appId: string): number {
  let h = 0;
  for (let i = 0; i < appId.length; i++) h = (h * 31 + appId.charCodeAt(i)) >>> 0;
  return h % 360;
}

export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return (words[0] ?? "?").slice(0, 2).toUpperCase();
  return ((words[0]?.[0] ?? "") + (words[1]?.[0] ?? "")).toUpperCase();
}

export function formatCountdown(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

const KIND_LABEL: Record<DeviceKind, string> = {
  bluetooth: "Bluetooth",
  wired: "Wired",
  usb: "USB",
  hdmi: "HDMI",
  network: "Wi-Fi",
  virtual: "Virtual",
  other: "Speaker",
};

/** What a device kind is called on cards. Kinds from a newer core read as "Speaker". */
export function kindLabel(kind: DeviceKind | string): string {
  return Object.hasOwn(KIND_LABEL, kind) ? KIND_LABEL[kind as DeviceKind] : "Speaker";
}

/** Below this a device's delay isn't worth mentioning. */
export const NOTABLE_LATENCY_MS = 500;

/**
 * A delay in seconds, rounded to what a person can hear: tenths under a
 * second (700 -> "0.7 s"), halves up to 10 s (1800 -> "2 s", 1300 -> "1.5 s"),
 * whole seconds past that.
 */
export function formatSeconds(ms: number): string {
  const s = Math.max(0, ms) / 1000;
  let rounded: number;
  if (s < 0.95) rounded = Math.round(s * 10) / 10;
  else if (s < 10) rounded = Math.round(s * 2) / 2;
  else rounded = Math.round(s);
  return `${rounded} s`;
}

/** "~2 s behind" for a device that plays notably late, else null. */
export function latencyLabel(latencyMs: number | null | undefined): string | null {
  if (typeof latencyMs !== "number" || !Number.isFinite(latencyMs) || latencyMs < NOTABLE_LATENCY_MS) return null;
  return `~${formatSeconds(latencyMs)} behind`;
}

const KIND_CODE: Record<DeviceKind, string> = {
  bluetooth: "BT",
  wired: "Wired",
  usb: "USB",
  hdmi: "HDMI",
  network: "Wi-Fi",
  virtual: "Virtual",
  other: "Speaker",
};

/** A delay as a readout: "145 ms" under a second, "~2 s" from there. */
export function latencyReadout(latencyMs: number | null | undefined): string | null {
  if (typeof latencyMs !== "number" || !Number.isFinite(latencyMs) || latencyMs < 0) return null;
  return latencyMs < 1000 ? `${Math.round(latencyMs)} ms` : `~${formatSeconds(latencyMs)}`;
}

/**
 * The mono line under a device's name, like a faceplate readout:
 * "BT · HCI0 · 145 MS", "WIRED · 21 MS", "OFFLINE · WI-FI".
 * `adapter` is shown only when the machine has more than one Bluetooth radio.
 */
export function deviceMeta(
  device: { kind: DeviceKind | string; connected: boolean; latency_ms: number | null },
  adapter: string | null,
): string {
  const kind = Object.hasOwn(KIND_CODE, device.kind) ? KIND_CODE[device.kind as DeviceKind] : "Speaker";
  const parts = [device.connected ? null : "Offline", kind, adapter, device.connected ? latencyReadout(device.latency_ms) : null];
  return parts
    .filter((p): p is string => !!p)
    .join(" · ")
    .toUpperCase();
}
