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

const OFF_NETWORK = "Couldn't reach your computer. Check that this phone is on the same Wi-Fi.";

async function postPair(
  body: Record<string, string>,
  expiredMessage: string,
  fetchImpl: typeof fetch,
): Promise<PairResult> {
  let res: Response;
  try {
    res = await fetchImpl("/pair", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  } catch {
    throw new Error(OFF_NETWORK);
  }
  if (!res.ok) {
    if (res.status === 400 || res.status === 401 || res.status === 403 || res.status === 404 || res.status === 410) {
      throw new Error(expiredMessage);
    }
    throw new Error(`Pairing failed (HTTP ${res.status}). Try again.`);
  }
  return parsePairResult(await res.json().catch(() => null));
}

function parsePairResult(body: unknown): PairResult {
  if (
    !body ||
    typeof body !== "object" ||
    typeof (body as PairResult).token !== "string" ||
    typeof (body as PairResult).server_name !== "string"
  ) {
    throw new Error("Your computer sent an unexpected answer. Update Boom Box and try again.");
  }
  return { token: (body as PairResult).token, server_name: (body as PairResult).server_name };
}

/** Swaps a one-time pairing code for a long-lived token (`POST /pair`). */
export async function pair(code: string, name: string, fetchImpl: typeof fetch = fetch): Promise<PairResult> {
  return postPair({ code, name }, "This pairing code has expired or was already used. Make a new one on your computer.", fetchImpl);
}

/** The same with the 6-digit code shown under the QR code. */
export async function pairWithPin(pin: string, name: string, fetchImpl: typeof fetch = fetch): Promise<PairResult> {
  return postPair(
    { pin: pin.replace(/\D/g, ""), name },
    "That code is wrong or has expired. Check the 6 digits under the QR code on your computer.",
    fetchImpl,
  );
}

/** Just the digits, at most 6: what the code box keeps as the user types. */
export function cleanPin(input: string): string {
  return input.replace(/\D/g, "").slice(0, 6);
}

/** Asks the computer to let this device in (`POST /api/pair-requests`); a paired screen answers. */
export async function askToPair(
  name: string,
  fetchImpl: typeof fetch = fetch,
): Promise<{ id: string; expiresInSecs: number }> {
  let res: Response;
  try {
    res = await fetchImpl("/api/pair-requests", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name }),
    });
  } catch {
    throw new Error(OFF_NETWORK);
  }
  if (res.status === 429) throw new Error("Too many devices are asking right now. Try again in a minute.");
  if (!res.ok) throw new Error(`Couldn't ask your computer (HTTP ${res.status}). Try again.`);
  const body = (await res.json().catch(() => null)) as { id?: unknown; expires_in_secs?: unknown } | null;
  if (typeof body?.id !== "string" || typeof body.expires_in_secs !== "number") {
    throw new Error("Your computer sent an unexpected answer. Update Boom Box and try again.");
  }
  return { id: body.id, expiresInSecs: body.expires_in_secs };
}

export type PairRequestAnswer = { status: "waiting" } | { status: "denied" } | { status: "expired" } | ({ status: "approved" } & PairResult);

/** Checks whether the computer answered (`GET /api/pair-requests/{id}`). */
export async function pairRequestAnswer(id: string, fetchImpl: typeof fetch = fetch): Promise<PairRequestAnswer> {
  const res = await fetchImpl(`/api/pair-requests/${encodeURIComponent(id)}`, { cache: "no-store" });
  const body = (await res.json().catch(() => null)) as { status?: unknown } | null;
  switch (body?.status) {
    case "waiting":
    case "denied":
    case "expired":
      return { status: body.status };
    case "approved":
      return { status: "approved", ...parsePairResult(body) };
    default:
      throw new Error("Your computer sent an unexpected answer. Update Boom Box and try again.");
  }
}

/** The computer's name, before pairing (`GET /api/info`, no token needed). */
export async function serverName(fetchImpl: typeof fetch = fetch): Promise<string | null> {
  try {
    const body = (await (await fetchImpl("/api/info")).json()) as { server_name?: unknown };
    return typeof body.server_name === "string" ? body.server_name : null;
  } catch {
    return null;
  }
}
