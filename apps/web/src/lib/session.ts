// SPDX-License-Identifier: Apache-2.0
// The client token: where it comes from (pairing, `#token=` fragment) and
// where it is kept (localStorage, best effort).

import { readItem, removeItem, writeItem } from "./storage";

const TOKEN_KEY = "boombox.token";
const SERVER_NAME_KEY = "boombox.server_name";

export function readToken(): string | null {
  const token = readItem(TOKEN_KEY);
  return token && token.length > 0 ? token : null;
}

export function saveToken(token: string): void {
  writeItem(TOKEN_KEY, token);
}

export function clearToken(): void {
  removeItem(TOKEN_KEY);
}

export function readServerName(): string | null {
  return readItem(SERVER_NAME_KEY);
}

export function saveServerName(name: string): void {
  writeItem(SERVER_NAME_KEY, name);
}

interface LocationLike {
  pathname: string;
  search: string;
  hash: string;
}

/** `#token=...` (desktop window, `boomboxd --local-url`), or null. */
export function tokenFromHash(hash: string): string | null {
  const params = new URLSearchParams(hash.replace(/^#/, ""));
  const token = params.get("token")?.trim();
  return token ? token : null;
}

/** The one-time code when the page was opened from a pairing QR (`/pair?code=`). */
export function pairingCode(location: LocationLike): string | null {
  if (location.pathname.replace(/\/+$/, "") !== "/pair") return null;
  const code = new URLSearchParams(location.search).get("code")?.trim();
  return code ? code : null;
}

/** A readable name for this device, e.g. "Pixel 8 · Chrome" or "iPhone · Safari". */
export function guessDeviceName(userAgent: string): string {
  const ua = userAgent;
  let device = "Web browser";
  if (/iPad/.test(ua)) device = "iPad";
  else if (/iPhone/.test(ua)) device = "iPhone";
  else if (/Android/.test(ua)) {
    // "Android 14; Pixel 8 Build/..." or "Android 14; SM-S911B)" -> model.
    const model = /Android[^;)]*;\s*([^;)]+?)(?:\s+Build\/[^;)]*)?[;)]/.exec(ua)?.[1]?.trim();
    device = model && model !== "K" && !/^wv$/i.test(model) ? model : "Android phone";
  } else if (/Macintosh|Mac OS X/.test(ua)) device = "Mac";
  else if (/Windows/.test(ua)) device = "Windows PC";
  else if (/CrOS/.test(ua)) device = "Chromebook";
  else if (/Linux/.test(ua)) device = "Linux PC";

  let browser: string | null = null;
  if (/Edg\//.test(ua)) browser = "Edge";
  else if (/SamsungBrowser\//.test(ua)) browser = "Samsung Internet";
  else if (/OPR\//.test(ua)) browser = "Opera";
  else if (/Firefox\/|FxiOS\//.test(ua)) browser = "Firefox";
  else if (/Chrome\/|CriOS\//.test(ua)) browser = "Chrome";
  else if (/Safari\//.test(ua)) browser = "Safari";

  return browser ? `${device} · ${browser}` : device;
}

export interface PairResult {
  token: string;
  server_name: string;
}

/** Swaps a one-time pairing code for a long-lived token (`POST /pair`). */
export async function pair(
  code: string,
  name: string,
  fetchImpl: typeof fetch = fetch,
): Promise<PairResult> {
  let res: Response;
  try {
    res = await fetchImpl("/pair", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code, name }),
    });
  } catch {
    throw new Error("Couldn't reach your computer. Check that this phone is on the same Wi-Fi.");
  }
  if (!res.ok) {
    if (res.status === 400 || res.status === 401 || res.status === 403 || res.status === 404 || res.status === 410) {
      throw new Error("This pairing code has expired or was already used. Make a new one on your computer.");
    }
    throw new Error(`Pairing failed (HTTP ${res.status}). Try again.`);
  }
  const body: unknown = await res.json().catch(() => null);
  if (
    !body ||
    typeof body !== "object" ||
    typeof (body as PairResult).token !== "string" ||
    typeof (body as PairResult).server_name !== "string"
  ) {
    throw new Error("Your computer sent an unexpected answer. Update Boom Box and try again.");
  }
  return body as PairResult;
}
