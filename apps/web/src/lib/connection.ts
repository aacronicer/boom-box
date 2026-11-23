// SPDX-License-Identifier: Apache-2.0
// WebSocket client for the Boom Box core: authenticates, reconnects with
// backoff, and turns `req_id`-tagged commands into promises.
//
// Flow: open `/ws` -> send `{"type":"auth","token"}` -> core sends `welcome`,
// `snapshot`, then events. The core rejects a bad token with an `error` event
// and close code 4401. A plain network drop before `welcome` never counts as
// a rejection: losing the token means walking back to the desktop to re-pair.

import type { Command, Event, Request } from "@boombox/protocol";

export type ConnectionStatus = "connecting" | "online" | "offline" | "unpaired";

/** The subset of the browser `WebSocket` this client uses (mockable in tests). */
export interface SocketLike {
  readonly readyState: number;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  send(data: string): void;
  close(code?: number, reason?: string): void;
}

export interface Timers {
  setTimeout(fn: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
}

export interface ConnectionOptions {
  /** Full WebSocket URL, e.g. `ws://192.168.1.20:47800/ws`. */
  url: string;
  token: string;
  /** Every parsed event from the core, including `ack` and `error`. */
  onEvent: (event: Event) => void;
  onStatus?: (status: ConnectionStatus) => void;
  /** The core rejected the token. The connection has stopped. */
  onAuthFailed?: () => void;
  createSocket?: (url: string) => SocketLike;
  /** How long `send()` waits for `ack` / `error`. Default 8 s. */
  requestTimeoutMs?: number;
  /** How long to wait for `welcome` after opening the socket (connect + auth). Default 10 s. */
  authTimeoutMs?: number;
  backoffBaseMs?: number;
  backoffMaxMs?: number;
  random?: () => number;
  timers?: Timers;
}

/** Why a `send()` failed. `message` is safe to show to the user. */
export class CommandError extends Error {
  constructor(
    message: string,
    readonly kind: "rejected" | "timeout" | "offline" | "closed",
  ) {
    super(message);
    this.name = "CommandError";
  }
}

const WS_OPEN = 1;

/** Close codes that mean "your credentials are bad" (the core uses 4401). */
const AUTH_CLOSE_CODES = new Set([1008, 4001, 4003, 4401, 4403]);
/** The core's close code for "no `auth` in time" (sent after an `error`); says nothing about the token. */
const CORE_AUTH_TIMEOUT = 4408;
/** The core couldn't check the token (e.g. database error): keep it and retry. */
const CORE_SERVER_ERROR = 1011;
/**
 * Pre-`welcome` closes in a row, each after the core sent an `error`, before we
 * give up on the token. Covers a proxy that loses the 4401 close code (1005 /
 * 1006); closes with no `error` (network drops, our own handshake timeout)
 * never count.
 */
const MAX_REJECTED_PRE_WELCOME = 3;

/**
 * Exponential backoff with jitter: grows from `base` to at most `max`, and the
 * actual wait is a random point in the upper half of the window, so many
 * clients don't reconnect in lockstep after a restart.
 */
export function backoffDelay(
  attempt: number,
  random: () => number = Math.random,
  base = 500,
  max = 10_000,
): number {
  const window = Math.min(max, base * 2 ** Math.max(0, attempt));
  return Math.round(window / 2 + random() * (window / 2));
}

/** Parses one frame from the core, or `null` if it is not a protocol event. */
export function parseEvent(data: unknown): Event | null {
  if (typeof data !== "string") return null;
  try {
    const value: unknown = JSON.parse(data);
    if (value && typeof value === "object" && typeof (value as { type?: unknown }).type === "string") {
      return value as Event;
    }
  } catch {
    // Not JSON; ignore.
  }
  return null;
}

/** The WebSocket URL of the core that served this page. */
export function socketUrl(location: { protocol: string; host: string }): string {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${location.host}/ws`;
}

interface Pending {
  resolve: () => void;
  reject: (err: CommandError) => void;
  timer: unknown;
}

export class Connection {
  private readonly opts: ConnectionOptions;
  private readonly timers: Timers;
  private socket: SocketLike | null = null;
  private currentStatus: ConnectionStatus = "offline";
  private stopped = true;
  private attempt = 0;
  private nextReqId = 1;
  private readonly pending = new Map<number, Pending>();
  private welcomed = false;
  private authSent = false;
  /** The core sent an `error` on this socket before `welcome`. */
  private preWelcomeError = false;
  private rejectedPreWelcome = 0;
  private retryTimer: unknown = null;
  private authTimer: unknown = null;

  constructor(opts: ConnectionOptions) {
    this.opts = opts;
    this.timers = opts.timers ?? {
      setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
      clearTimeout: (h) => globalThis.clearTimeout(h as ReturnType<typeof setTimeout>),
    };
  }

  get status(): ConnectionStatus {
    return this.currentStatus;
  }

  /** Opens the socket and keeps it open until `stop()`. */
  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    this.attempt = 0;
    this.open();
  }

  /** Closes the socket and stops reconnecting. Pending requests are rejected. */
  stop(status: ConnectionStatus = "offline"): void {
    this.stopped = true;
    this.clearRetry();
    this.clearAuthTimer();
    const socket = this.socket;
    this.socket = null;
    if (socket) {
      this.detach(socket);
      try {
        socket.close(1000, "client stopped");
      } catch {
        // Already closed.
      }
    }
    this.failPending("closed", "Disconnected from Boom Box.");
    this.setStatus(status);
  }

  /** Skips the backoff wait and reconnects now (e.g. the page became visible). */
  retryNow(): void {
    if (this.stopped || this.socket) return;
    this.clearRetry();
    this.attempt = 0;
    this.open();
  }

  /**
   * Sends a command tagged with a fresh `req_id`. Resolves on `ack`, rejects
   * with a {@link CommandError} on `error`, timeout, or if the socket drops.
   */
  send(command: Command): Promise<void> {
    if (!this.socket || this.currentStatus !== "online" || this.socket.readyState !== WS_OPEN) {
      return Promise.reject(new CommandError("Not connected to Boom Box.", "offline"));
    }
    const reqId = this.nextReqId++;
    if (this.nextReqId > 0xffff_fff0) this.nextReqId = 1;
    const request: Request = { ...command, req_id: reqId };
    const socket = this.socket;
    return new Promise<void>((resolve, reject) => {
      const timer = this.timers.setTimeout(() => {
        this.pending.delete(reqId);
        reject(new CommandError("Boom Box didn't answer in time.", "timeout"));
      }, this.opts.requestTimeoutMs ?? 8_000);
      this.pending.set(reqId, { resolve, reject, timer });
      try {
        socket.send(JSON.stringify(request));
      } catch {
        this.settle(reqId, new CommandError("Not connected to Boom Box.", "offline"));
      }
    });
  }

  /** Sends a command without waiting for an answer. Returns false if offline. */
  post(command: Command): boolean {
    const socket = this.socket;
    if (!socket || this.currentStatus !== "online" || socket.readyState !== WS_OPEN) return false;
    try {
      socket.send(JSON.stringify(command));
      return true;
    } catch {
      return false;
    }
  }

  // ------------------------------------------------------------------

  private open(): void {
    this.setStatus("connecting");
    this.welcomed = false;
    this.authSent = false;
    this.preWelcomeError = false;
    let socket: SocketLike;
    try {
      socket = (this.opts.createSocket ?? ((u) => new WebSocket(u) as unknown as SocketLike))(this.opts.url);
    } catch {
      this.scheduleRetry();
      return;
    }
    this.socket = socket;

    // One deadline for connect + auth: a socket stuck in CONNECTING (phone
    // switched networks, host unreachable) can otherwise hang for minutes,
    // and `retryNow()` can't help while a socket exists.
    this.clearAuthTimer();
    this.authTimer = this.timers.setTimeout(() => {
      this.authTimer = null;
      if (this.socket === socket && !this.welcomed) {
        try {
          socket.close(4000, "handshake timeout");
        } catch {
          // ignore
        }
        this.onClosed(socket, 1006);
      }
    }, this.opts.authTimeoutMs ?? 10_000);

    socket.onopen = () => {
      if (this.socket !== socket) return;
      const auth: Command = { type: "auth", token: this.opts.token };
      try {
        socket.send(JSON.stringify(auth));
        this.authSent = true;
      } catch {
        // onclose follows.
      }
    };

    socket.onmessage = (ev) => {
      if (this.socket !== socket) return;
      const event = parseEvent(ev.data);
      if (event) this.onEvent(event);
    };

    socket.onclose = (ev) => this.onClosed(socket, ev.code);
    socket.onerror = () => {
      // Browsers always follow `error` with `close`; handle it there.
    };
  }

  private onEvent(event: Event): void {
    switch (event.type) {
      case "welcome":
        this.welcomed = true;
        this.rejectedPreWelcome = 0;
        this.attempt = 0;
        this.clearAuthTimer();
        this.setStatus("online");
        break;
      case "ack":
        this.settle(event.req_id, null);
        break;
      case "error":
        if (!this.welcomed) this.preWelcomeError = true;
        if (event.req_id !== null) {
          this.settle(event.req_id, new CommandError(event.message, "rejected"));
        }
        break;
      default:
        break;
    }
    this.opts.onEvent(event);
  }

  private onClosed(socket: SocketLike, code: number): void {
    if (this.socket !== socket) return;
    this.detach(socket);
    this.socket = null;
    this.clearAuthTimer();
    this.failPending("closed", "Lost connection to Boom Box.");
    if (this.stopped) return;

    if (this.authSent && !this.welcomed) {
      let rejected = AUTH_CLOSE_CODES.has(code);
      if (
        !rejected &&
        this.preWelcomeError &&
        code !== CORE_AUTH_TIMEOUT &&
        code !== CORE_SERVER_ERROR
      ) {
        rejected = ++this.rejectedPreWelcome >= MAX_REJECTED_PRE_WELCOME;
      }
      if (rejected) {
        this.rejectedPreWelcome = 0;
        this.stop("unpaired");
        this.opts.onAuthFailed?.();
        return;
      }
    } else if (this.welcomed && AUTH_CLOSE_CODES.has(code)) {
      // The core revoked this client.
      this.stop("unpaired");
      this.opts.onAuthFailed?.();
      return;
    }
    this.scheduleRetry();
  }

  private scheduleRetry(): void {
    this.setStatus("offline");
    this.clearRetry();
    const delay = backoffDelay(
      this.attempt++,
      this.opts.random,
      this.opts.backoffBaseMs,
      this.opts.backoffMaxMs,
    );
    this.retryTimer = this.timers.setTimeout(() => {
      this.retryTimer = null;
      if (!this.stopped) this.open();
    }, delay);
  }

  private settle(reqId: number, error: CommandError | null): void {
    const p = this.pending.get(reqId);
    if (!p) return;
    this.pending.delete(reqId);
    this.timers.clearTimeout(p.timer);
    if (error) p.reject(error);
    else p.resolve();
  }

  private failPending(kind: CommandError["kind"], message: string): void {
    for (const id of [...this.pending.keys()]) {
      this.settle(id, new CommandError(message, kind));
    }
  }

  private detach(socket: SocketLike): void {
    socket.onopen = null;
    socket.onmessage = null;
    socket.onclose = null;
    socket.onerror = null;
  }

  private clearRetry(): void {
    if (this.retryTimer !== null) {
      this.timers.clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private clearAuthTimer(): void {
    if (this.authTimer !== null) {
      this.timers.clearTimeout(this.authTimer);
      this.authTimer = null;
    }
  }

  private setStatus(status: ConnectionStatus): void {
    if (status === this.currentStatus) return;
    this.currentStatus = status;
    this.opts.onStatus?.(status);
  }
}
