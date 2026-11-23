// SPDX-License-Identifier: Apache-2.0
// Display helpers shared by the cards.

import type { Stream } from "@boombox/protocol";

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
