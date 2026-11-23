// SPDX-License-Identifier: Apache-2.0
// The one live connection of this page, wired to the store. Components call
// `command()` and never touch the socket.

import type { Command } from "@boombox/protocol";

import { useApp } from "../store";
import { CommandError, Connection, socketUrl } from "./connection";
import {
  clearToken,
  guessDeviceName,
  pair,
  pairingCode,
  readToken,
  saveServerName,
  saveToken,
  tokenFromHash,
} from "./session";

let connection: Connection | null = null;

function connect(token: string): void {
  connection?.stop();
  const store = useApp.getState();
  connection = new Connection({
    url: socketUrl(window.location),
    token,
    onEvent: (event) => {
      if (event.type === "welcome") saveServerName(event.server_name);
      useApp.getState().dispatch(event);
    },
    onStatus: (status) => useApp.getState().setStatus(status),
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
  store.setPairing({ status: "loading", requestedAt: Date.now() });
  // Untagged on purpose: the core answers with `pairing`, not `ack`.
  if (!connection?.post({ type: "create_pairing" })) {
    store.setPairing({ status: "failed", message: "Not connected to Boom Box." });
  }
}

/** Reconnects at once if we were waiting out a backoff (tab woke up, network back). */
function wake(): void {
  if (document.visibilityState === "visible") connection?.retryNow();
}

/** Figures out the token (fragment, pairing code or storage) and connects. */
export async function boot(): Promise<void> {
  const store = useApp.getState();
  document.addEventListener("visibilitychange", wake);
  window.addEventListener("online", wake);

  const hashToken = tokenFromHash(window.location.hash);
  if (hashToken) {
    saveToken(hashToken);
    history.replaceState(null, "", window.location.pathname + window.location.search);
  }

  let token = hashToken;
  const code = pairingCode(window.location);
  if (code) {
    store.setStatus("unpaired");
    store.setPairingIn({ phase: "working" });
    try {
      const result = await pair(code, guessDeviceName(navigator.userAgent));
      token = result.token;
      saveToken(result.token);
      saveServerName(result.server_name);
      useApp.getState().setPairingIn({ phase: "idle" });
    } catch (err) {
      const message = err instanceof Error ? err.message : "Pairing failed.";
      useApp.getState().setPairingIn({ phase: "failed", message });
      // Already paired from an earlier visit: keep going, just say so.
      if (token ?? readToken()) useApp.getState().toast("warning", message);
    }
    history.replaceState(null, "", "/");
  }

  token ??= readToken();
  if (token) {
    connect(token);
  } else {
    useApp.getState().setStatus("unpaired");
  }
}
