// SPDX-License-Identifier: Apache-2.0
// Pure helpers for multi-device routing: what the device picker starts with,
// how "All devices" behaves, and how a set of devices is summarised on cards.

import type { Device, DeviceId, SavedRoute, Stream } from "@boombox/protocol";

import { NOTABLE_LATENCY_MS, formatSeconds } from "./format";

/**
 * The picker's rows: every connected device, then only those offline devices
 * the app's saved route still includes (so they can be unticked). Other
 * remembered-but-absent devices stay out of the way. Core order within each.
 */
export function pickerDevices(devices: readonly Device[], keep: Iterable<DeviceId> = []): Device[] {
  const kept = new Set(keep);
  return [...devices.filter((d) => d.connected), ...devices.filter((d) => !d.connected && kept.has(d.id))];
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
  // A tab routed on its own starts from where it plays, not its app's route.
  const ids = !stream.pinned && route && route.device_ids.length > 0 ? route.device_ids : stream.device_ids;
  const known = new Set(devices.map((d) => d.id));
  return [...new Set(ids)].filter((id) => known.has(id));
}

/** App ids of browsers, whose streams are tabs. */
const BROWSERS = /^(firefox|librewolf|waterfox|google-chrome|chrome|chromium|brave|msedge|microsoft-edge|opera|vivaldi|zen|floorp|epiphany)/;

/** What one of an app's streams is called: a tab for browsers, else a stream. */
export function streamNoun(appId: string): "tab" | "stream" {
  return BROWSERS.test(appId.toLowerCase()) ? "tab" : "stream";
}

/** How many live streams the stream's app has (e.g. playing browser tabs). */
export function siblingCount(streams: readonly Stream[], stream: Stream): number {
  return streams.filter((s) => s.app_id === stream.app_id).length;
}

/**
 * Whether routing this stream should move only it: when its app has several
 * streams (tabs), each one goes its own way and nothing is saved.
 */
export function routesAlone(streams: readonly Stream[], stream: Stream): boolean {
  return siblingCount(streams, stream) > 1;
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

// ----------------------------------------------------------------------
// Radios and delays
// ----------------------------------------------------------------------

/** The Bluetooth adapter a device uses, or null (not Bluetooth, unknown, or a core older than v3). */
export function adapterOf(device: Device): string | null {
  const adapter = device.kind === "bluetooth" ? device.bluetooth_adapter : null;
  return typeof adapter === "string" && adapter !== "" ? adapter : null;
}

/** The distinct Bluetooth adapters among `devices`, in first-seen order. */
export function bluetoothAdapters(devices: readonly Device[]): string[] {
  const seen = new Set<string>();
  for (const d of devices) {
    const a = adapterOf(d);
    if (a) seen.add(a);
  }
  return [...seen];
}

/**
 * Only machines with more than one Bluetooth radio name the adapter on cards
 * ("Bluetooth · hci1"); on a single-radio machine it would just be jargon.
 */
export function showBluetoothAdapters(devices: readonly Device[]): boolean {
  return bluetoothAdapters(devices).length > 1;
}

/** "A", "A and B", "A, B and C". */
export function joinNames(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

export interface PickerWarning {
  kind: "shared_radio" | "slow_member";
  /** Stable React key. */
  key: string;
  text: string;
}

/**
 * Heads-ups for the devices checked in the picker:
 *
 * - **shared_radio**: two or more connected Bluetooth devices on the same
 *   adapter share its airtime (on many laptops also the Wi-Fi antenna), so
 *   playing on all of them may stutter. One warning per crowded adapter. The
 *   fix suggests another of the machine's adapters only when the pick leaves
 *   one free; otherwise it suggests buying one.
 * - **slow_member**: the group waits for its slowest member (the core turns on
 *   latency compensation), so one Wi-Fi speaker 2 s behind delays every
 *   device. Shown when the slowest checked device is at least 500 ms behind
 *   the fastest. A device with an unknown delay counts as having none, since
 *   that is what local outputs that don't report one are like.
 */
export function pickerWarnings(devices: readonly Device[], checkedIds: Iterable<DeviceId>): PickerWarning[] {
  const checkedSet = new Set(checkedIds);
  const checked = devices.filter((d) => checkedSet.has(d.id));
  const warnings: PickerWarning[] = [];

  const byAdapter = new Map<string, Device[]>();
  for (const d of checked) {
    const adapter = d.connected ? adapterOf(d) : null;
    if (!adapter) continue;
    const list = byAdapter.get(adapter) ?? [];
    list.push(d);
    byAdapter.set(adapter, list);
  }
  const adapters = bluetoothAdapters(devices);
  for (const [adapter, members] of byAdapter) {
    if (members.length < 2) continue;
    // Moving a device only helps if it lands on an adapter this pick doesn't already use.
    const spare = adapters.some((a) => a !== adapter && !byAdapter.has(a));
    const fix = spare
      ? members.length === 2
        ? "Pairing one of them with another of your Bluetooth adapters fixes this."
        : "Pairing some of them with another of your Bluetooth adapters helps."
      : adapters.length > 1
        ? "Another USB Bluetooth adapter fixes this."
        : "A second USB Bluetooth adapter fixes this.";
    const who =
      members.length === 2
        ? `${joinNames(members.map((d) => chipName(d.id, devices)))} share one Bluetooth radio`
        : `These ${members.length} Bluetooth devices share one radio`;
    warnings.push({ kind: "shared_radio", key: `radio:${adapter}`, text: `${who} and may stutter. ${fix}` });
  }

  if (checked.length >= 2) {
    const delay = (d: Device) =>
      typeof d.latency_ms === "number" && Number.isFinite(d.latency_ms) ? Math.max(0, d.latency_ms) : 0;
    let slowest = checked[0] as Device;
    let fastest = delay(slowest);
    for (const d of checked) {
      if (delay(d) > delay(slowest)) slowest = d;
      fastest = Math.min(fastest, delay(d));
    }
    if (delay(slowest) - fastest >= NOTABLE_LATENCY_MS) {
      warnings.push({
        kind: "slow_member",
        key: `slow:${slowest.id}`,
        text: `${chipName(slowest.id, devices)} plays about ${formatSeconds(delay(slowest))} behind, so the others wait for it. Fine for music, not for video.`,
      });
    }
  }
  return warnings;
}
