// SPDX-License-Identifier: Apache-2.0
// The one live connection of this page, wired to the store. Components call
// `command()` and never touch the socket.

import type { Command } from "@boombox/protocol";

import { useApp } from "../store";
import { CommandError, Connection, socketUrl } from "./connection";
import { SILENT, setLevels, wantLevels } from "./levels";
import { clientName, isInstalled, wantsGetApp } from "./install";
import type { ScanTarget } from "./scan";
import {
  type PairRequestAnswer,
  type PairResult,
  askToPair,
  clearToken,
  guessDeviceName,
  pair,
  pairRequestAnswer,
  pairWithPin,
  pairingCode,
  readToken,
  saveServerName,
  saveToken,
  tokenFromHash,
} from "./session";

let connection: Connection | null = null;
/** Set by `#pair` (the desktop tray's "Connect phone…"); opens the QR once online. */
let pairWhenOnline = false;

function openPendingPairing(): void {
  if (pairWhenOnline && useApp.getState().status === "online") {
    pairWhenOnline = false;
    requestPairing();
  }
}

/**
 * Handles one-shot actions in the URL fragment (`#pair`, possibly combined
 * with `#token=…&pair` on first load). `boot` strips the fragment itself.
 */
function consumeHashActions(hash: string): void {
  const params = new URLSearchParams(hash.replace(/^#/, ""));
  if (!params.has("pair")) return;
  pairWhenOnline = true;
  openPendingPairing();
}

function onHashChange(): void {
  const hash = window.location.hash;
  if (!hash) return;
  history.replaceState(null, "", window.location.pathname + window.location.search);
  consumeHashActions(hash);
}

function connect(token: string): void {
  connection?.stop();
  const store = useApp.getState();
  connection = new Connection({
    url: socketUrl(window.location),
    token,
    onEvent: (event) => {
      // Levels go straight to the meters, never through the store.
      if (event.type === "levels") return setLevels(event);
      if (event.type === "welcome") saveServerName(event.server_name);
      useApp.getState().dispatch(event);
      if (event.type === "snapshot") openPendingPairing();
      // A phone used the code on screen: show a fresh one for the next (e.g.
      // the home-screen app after the browser), keeping the "paired" note.
      if (event.type === "client_paired" && useApp.getState().pairing.status === "ready") requestPairing();
    },
    onStatus: (status) => {
      useApp.getState().setStatus(status);
      if (status === "online") syncLevelWatch();
      else setLevels(SILENT);
    },
    onAuthFailed: () => {
      clearToken();
      useApp.getState().resetCore();
    },
  });
  store.setStatus("connecting");
  connection.start();
}

/** Sends a command and waits for the core's answer. Failures become toasts. */
export async function command(cmd: Command): Promise<boolean> {
  if (!connection) {
    useApp.getState().toast("error", "Not connected to Boom Box.");
    return false;
  }
  try {
    await connection.send(cmd);
    return true;
  } catch (err) {
    const text = err instanceof CommandError ? err.message : "Something went wrong.";
    useApp.getState().toast("error", text);
    return false;
  }
}

/** Asks the core for a pairing QR; the answer arrives as a `pairing` event. */
export function requestPairing(): void {
  const store = useApp.getState();
  const prev = store.pairing;
  store.setPairing({ status: "loading", requestedAt: Date.now(), paired: prev.status === "ready" ? prev.paired : null });
  // Untagged on purpose: the core answers with `pairing`, not `ack`.
  if (!connection?.post({ type: "create_pairing" })) {
    store.setPairing({ status: "failed", message: "Not connected to Boom Box." });
  }
}

/** Reconnects at once if we were waiting out a backoff (tab woke up, network back). */
function wake(): void {
  if (document.visibilityState === "visible") connection?.retryNow();
}

/** Levels flow only while the meters are on screen (window shown, phone awake). */
function syncLevelWatch(): void {
  const on = wantLevels(document);
  connection?.post({ type: "watch_levels", on });
  if (!on) setLevels(SILENT);
}

/**
 * Swaps a one-time code for a token and keeps it. Returns the token, or null
 * (the failure is shown on the pairing screen, or as a toast if this phone was
 * already paired and can carry on).
 */
async function pairWithCode(code: string): Promise<string | null> {
  return finishPairing(() => pair(code, thisDeviceName()));
}

/** What the computer's list calls this phone, e.g. "iPhone · Home screen app". */
function thisDeviceName(): string {
  return clientName(guessDeviceName(navigator.userAgent), isInstalled());
}

/** Runs one way of getting a token, then keeps it (see `pairWithCode`). */
async function finishPairing(get: () => Promise<PairResult>): Promise<string | null> {
  const store = useApp.getState();
  store.setPairingIn({ phase: "working" });
  try {
    const result = await get();
    saveToken(result.token);
    saveServerName(result.server_name);
    useApp.getState().setPairingIn({ phase: "idle" });
    // Paired in a phone's browser: next, offer the home-screen app.
    if (wantsGetApp()) useApp.getState().setGetApp(true);
    return result.token;
  } catch (err) {
    const message = err instanceof Error ? err.message : "Pairing failed.";
    useApp.getState().setPairingIn({ phase: "failed", message });
    if (readToken()) useApp.getState().toast("warning", message);
    return null;
  }
}

/** Pairs with the 6 digits shown under the QR code, then connects. */
export async function pairWithDigits(pin: string): Promise<void> {
  const token = await finishPairing(() => pairWithPin(pin, thisDeviceName()));
  if (token) connect(token);
}

/** How often the phone checks whether the computer said yes. */
const APPROVAL_POLL_MS = 1500;
let approvalRun = 0;

/**
 * Asks the computer to let this phone in; someone presses Allow there. No
 * camera, no code: the app already knows which computer it belongs to.
 */
export async function pairByApproval(): Promise<void> {
  const run = ++approvalRun;
  const store = useApp.getState();
  store.setPairingIn({ phase: "working" });
  let id: string;
  try {
    const req = await askToPair(thisDeviceName());
    id = req.id;
    store.setPairingIn({ phase: "waiting", expiresAt: Date.now() + req.expiresInSecs * 1000 });
  } catch (err) {
    store.setPairingIn({ phase: "failed", message: err instanceof Error ? err.message : "Couldn't ask your computer." });
    return;
  }
  for (;;) {
    await new Promise((r) => setTimeout(r, APPROVAL_POLL_MS));
    if (run !== approvalRun) return; // cancelled or asked again
    let answer: PairRequestAnswer;
    try {
      answer = await pairRequestAnswer(id);
    } catch {
      continue; // a dropped request; the next check usually works
    }
    if (run !== approvalRun) return;
    if (answer.status === "waiting") continue;
    if (answer.status === "approved") {
      const token = await finishPairing(async () => answer);
      if (token) connect(token);
    } else {
      useApp.getState().setPairingIn({
        phase: "failed",
        message:
          answer.status === "denied"
            ? "Your computer said no. Ask again if that was a mistake."
            : "No answer from your computer. Make sure Boom Box is open there, then ask again.",
      });
    }
    return;
  }
}

/** Stops waiting for the computer's answer. */
export function cancelApproval(): void {
  approvalRun++;
  useApp.getState().setPairingIn({ phase: "idle" });
}

/**
 * A pairing QR scanned inside the app: pair in place when it comes from this
 * computer; otherwise open the other computer's address (which pairs there).
 */
export async function pairFromScan(target: ScanTarget): Promise<void> {
  if (target.kind === "elsewhere") {
    useApp.getState().toast("info", `Opening Boom Box on ${target.host}…`);
    window.location.assign(target.url);
    return;
  }
  const token = await pairWithCode(target.code);
  if (token) {
    useApp.getState().toast("info", "Paired. This phone controls Boom Box now.");
    connect(token);
  }
}

/** Figures out the token (fragment, pairing code or storage) and connects. */
export async function boot(): Promise<void> {
  const store = useApp.getState();
  document.addEventListener("visibilitychange", wake);
  document.addEventListener("visibilitychange", syncLevelWatch);
  window.addEventListener("online", wake);
  window.addEventListener("hashchange", onHashChange);

  const initialHash = window.location.hash;
  const hashToken = tokenFromHash(initialHash);
  if (hashToken) saveToken(hashToken);
  if (initialHash) {
    history.replaceState(null, "", window.location.pathname + window.location.search);
    consumeHashActions(initialHash);
  }

  let token = hashToken;
  const code = pairingCode(window.location);
  if (code) {
    store.setStatus("unpaired");
    token = (await pairWithCode(code)) ?? token;
    history.replaceState(null, "", "/");
  }

  token ??= readToken();
  if (token) {
    connect(token);
  } else {
    useApp.getState().setStatus("unpaired");
  }
}
