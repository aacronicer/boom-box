// SPDX-License-Identifier: Apache-2.0
// Pure helpers for multi-device routing: what the device picker starts with,
// how "All devices" behaves, and how a set of devices is summarised on cards.

import type { Device, DeviceId, SavedRoute, Stream } from "@boombox/protocol";

/** Picker order: connected devices first, then offline ones, each in the core's order. */
export function pickerDevices(devices: readonly Device[]): Device[] {
  return [...devices.filter((d) => d.connected), ...devices.filter((d) => !d.connected)];
}

/**
 * What the picker pre-checks: the app's saved route if it has one (that is
 * what the core replays), else the devices the stream plays on right now.
 * Ids the UI doesn't know are dropped so every checked id has a visible row.
 */
export function initialSelection(
  stream: Stream,
  routes: readonly SavedRoute[],
  devices: readonly Device[],
): DeviceId[] {
  const route = routes.find((r) => r.app_id === stream.app_id);
  const ids = route && route.device_ids.length > 0 ? route.device_ids : stream.device_ids;
  const known = new Set(devices.map((d) => d.id));
  return [...new Set(ids)].filter((id) => known.has(id));
}

export type AllState = "all" | "some" | "none";

/** Whether every, some or none of the connected devices is checked. */
export function allConnectedState(selected: ReadonlySet<DeviceId>, devices: readonly Device[]): AllState {
  const connected = devices.filter((d) => d.connected);
  const checked = connected.filter((d) => selected.has(d.id)).length;
  if (connected.length > 0 && checked === connected.length) return "all";
  return checked === 0 ? "none" : "some";
}

/**
 * The "All devices" toggle: checks every connected device, or unchecks them
 * all when they already are. Checked offline devices are left alone.
 */
export function toggleAllConnected(selected: ReadonlySet<DeviceId>, devices: readonly Device[]): Set<DeviceId> {
  const next = new Set(selected);
  const all = allConnectedState(selected, devices) === "all";
  for (const d of devices) {
    if (!d.connected) continue;
    if (all) next.delete(d.id);
    else next.add(d.id);
  }
  return next;
}

export function toggleOne(selected: ReadonlySet<DeviceId>, id: DeviceId): Set<DeviceId> {
  const next = new Set(selected);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}

/** The picker's main button. */
export function primaryLabel(count: number): string {
  if (count <= 0) return "Pick a device";
  if (count === 1) return "Play here";
  return `Play on ${count} devices`;
}

/**
 * PipeWire names often end in a profile ("Built-in Audio Analog Stereo",
 * "HDA NVidia Digital Stereo (HDMI 2)"). Chips drop it; the kind icon already
 * says what the device is.
 */
export function shortDeviceName(name: string): string {
  const short = name
    .replace(/\s+(?:(?:analog|digital|pro)\s+)?(?:stereo|mono|surround(?:\s+\d\.\d)?)(?:\s*\([^)]*\))?\s*$/i, "")
    .trim();
  return short || name.trim() || name;
}

/**
 * The short name for a device on a chip, unless that would make it look like
 * another device ("HDA NVidia Digital Stereo (HDMI 2)" and "(HDMI 3)" both
 * shorten to "HDA NVidia"); then the full name is kept.
 */
export function chipName(id: DeviceId, devices: readonly Device[]): string {
  const device = devices.find((d) => d.id === id);
  if (!device) return id;
  const short = shortDeviceName(device.name);
  const clash = devices.some((d) => d.id !== id && shortDeviceName(d.name) === short && d.name !== device.name);
  return clash ? device.name : short;
}

/** One device shown on a stream card. */
export interface DeviceChip {
  id: DeviceId;
  device: Device | undefined;
  /** Offline: either a group member that dropped, or a saved device waiting to connect. */
  offline: boolean;
  /** False for a saved device the stream isn't on yet (it joins when it connects). */
  playing: boolean;
}

/**
 * Where a stream plays: its current devices, then the saved route's offline
 * devices that will join when they connect.
 */
export function streamChips(
  stream: Stream,
  route: SavedRoute | undefined,
  devices: readonly Device[],
): DeviceChip[] {
  const byId = new Map(devices.map((d) => [d.id, d]));
  const chips: DeviceChip[] = stream.device_ids.map((id) => {
    const device = byId.get(id);
    return { id, device, offline: device ? !device.connected : false, playing: true };
  });
  const current = new Set(stream.device_ids);
  for (const id of route?.device_ids ?? []) {
    if (current.has(id)) continue;
    const device = byId.get(id);
    if (device && !device.connected) chips.push({ id, device, offline: true, playing: false });
  }
  return chips;
}

/** Up to `max` items, plus how many more there are (3 chips → 2 + "+1"). */
export function summarize<T>(items: readonly T[], max = 2): { shown: T[]; more: number } {
  if (items.length <= max) return { shown: [...items], more: 0 };
  return { shown: items.slice(0, max), more: items.length - max };
}

/** Names of the other devices a stream plays on, besides `deviceId`. */
export function alsoOn(stream: Stream, deviceId: DeviceId, devices: readonly Device[]): string[] {
  return stream.device_ids.filter((id) => id !== deviceId).map((id) => chipName(id, devices));
}

/** "also on JBL", "also on 2 more", or null when the stream plays only here. */
export function alsoOnLabel(names: readonly string[]): string | null {
  if (names.length === 0) return null;
  if (names.length === 1) return `also on ${names[0]}`;
  return `also on ${names.length} more`;
}

/** A saved route's devices, resolved for display. */
export interface RouteTarget {
  id: DeviceId;
  device: Device | undefined;
  name: string;
  offline: boolean;
}

export function routeTargets(route: SavedRoute, devices: readonly Device[]): RouteTarget[] {
  const byId = new Map(devices.map((d) => [d.id, d]));
  return route.device_ids.map((id) => {
    const device = byId.get(id);
    return { id, device, name: device?.name ?? id, offline: !device?.connected };
  });
}
