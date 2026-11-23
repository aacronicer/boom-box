// SPDX-License-Identifier: Apache-2.0
import type { Event } from "@boombox/protocol";
import { beforeEach, describe, expect, test } from "bun:test";

import {
  CommandError,
  Connection,
  type ConnectionOptions,
  type ConnectionStatus,
  type SocketLike,
  type Timers,
  backoffDelay,
  parseEvent,
  socketUrl,
} from "./connection";

class MockSocket implements SocketLike {
  readyState = 0;
  sent: unknown[] = [];
  closed: { code?: number } | null = null;
  onopen: SocketLike["onopen"] = null;
  onmessage: SocketLike["onmessage"] = null;
  onclose: SocketLike["onclose"] = null;
  onerror: SocketLike["onerror"] = null;

  constructor(readonly url: string) {}

  send(data: string) {
    if (this.readyState !== 1) throw new Error("not open");
    this.sent.push(JSON.parse(data));
  }
  close(code?: number) {
    this.closed = { code };
    this.readyState = 3;
  }

  // Test helpers: what the server would do.
  open() {
    this.readyState = 1;
    this.onopen?.({});
  }
  receive(event: Event | string) {
    this.onmessage?.({ data: typeof event === "string" ? event : JSON.stringify(event) });
  }
  drop(code: number) {
    this.readyState = 3;
    this.onclose?.({ code });
  }
}

/** Manual clock: timers run only when `advance` passes their deadline. */
class FakeTimers implements Timers {
  now = 0;
  private seq = 0;
  private timers = new Map<number, { at: number; fn: () => void }>();

  setTimeout(fn: () => void, ms: number) {
    const id = ++this.seq;
    this.timers.set(id, { at: this.now + ms, fn });
    return id;
  }
  clearTimeout(handle: unknown) {
    this.timers.delete(handle as number);
  }
  advance(ms: number) {
    const end = this.now + ms;
    for (;;) {
      let next: [number, { at: number; fn: () => void }] | undefined;
      for (const entry of this.timers) if (entry[1].at <= end && (!next || entry[1].at < next[1].at)) next = entry;
      if (!next) break;
      this.timers.delete(next[0]);
      this.now = next[1].at;
      next[1].fn();
    }
    this.now = end;
  }
  get pending() {
    return this.timers.size;
  }
}

const welcome: Event = { type: "welcome", server_name: "desk", protocol_version: 2 };

let sockets: MockSocket[];
let events: Event[];
let statuses: ConnectionStatus[];
let authFailures: number;
let timers: FakeTimers;

function make(over: Partial<ConnectionOptions> = {}) {
  return new Connection({
    url: "ws://core/ws",
    token: "secret",
    onEvent: (e) => events.push(e),
    onStatus: (s) => statuses.push(s),
    onAuthFailed: () => authFailures++,
    createSocket: (url) => {
      const s = new MockSocket(url);
      sockets.push(s);
      return s;
    },
    timers,
    random: () => 0.5,
    ...over,
  });
}

const last = () => {
  const s = sockets.at(-1);
  if (!s) throw new Error("no socket");
  return s;
};

/** Advances the clock just until the next socket is created. */
function untilReconnect() {
  const n = sockets.length;
  for (let i = 0; i < 20_000 && sockets.length === n; i++) timers.advance(1);
  if (sockets.length !== n + 1) throw new Error("expected exactly one reconnect");
}

/** Starts a connection and walks it to `online`. */
function online(over: Partial<ConnectionOptions> = {}) {
  const c = make(over);
  c.start();
  last().open();
  last().receive(welcome);
  return c;
}

beforeEach(() => {
  sockets = [];
  events = [];
  statuses = [];
  authFailures = 0;
  timers = new FakeTimers();
});

describe("handshake", () => {
  test("sends auth first and goes online on welcome", () => {
    const c = make();
    c.start();
    expect(c.status).toBe("connecting");
    expect(last().url).toBe("ws://core/ws");
    last().open();
    expect(last().sent).toEqual([{ type: "auth", token: "secret" }]);
    last().receive(welcome);
    expect(c.status).toBe("online");
    expect(statuses).toEqual(["connecting", "online"]);
    expect(events).toEqual([welcome]);
  });

  test("forwards events and ignores frames that are not protocol events", () => {
    online();
    last().receive("not json");
    last().receive(JSON.stringify({ nope: 1 }));
    last().receive({ type: "fallback_changed", device_id: null });
    expect(events.map((e) => e.type)).toEqual(["welcome", "fallback_changed"]);
  });

  test("a socket closed after auth but before welcome means a bad token", () => {
    const c = make();
    c.start();
    last().open();
    last().drop(1008);
    expect(authFailures).toBe(1);
    expect(c.status).toBe("unpaired");
    timers.advance(60_000);
    expect(sockets).toHaveLength(1); // no reconnect
  });

  test("the core's 4401 close after auth clears the token", () => {
    const c = make();
    c.start();
    last().open();
    last().receive({ type: "error", req_id: null, message: "unknown token; pair this device again" });
    last().drop(4401);
    expect(authFailures).toBe(1);
    expect(c.status).toBe("unpaired");
    timers.advance(60_000);
    expect(sockets).toHaveLength(1);
  });

  test("network drops before welcome never clear the token", () => {
    const c = make();
    c.start();
    for (let i = 0; i < 6; i++) {
      last().open();
      last().drop(i % 2 ? 1006 : 1005);
      expect(c.status).toBe("offline");
      untilReconnect();
    }
    expect(authFailures).toBe(0);
    expect(sockets).toHaveLength(7);
  });

  test("repeated handshake timeouts never clear the token", () => {
    const c = make({ authTimeoutMs: 1000 });
    c.start();
    for (let i = 0; i < 5; i++) {
      last().open();
      timers.advance(1000);
      expect(c.status).toBe("offline");
      untilReconnect();
    }
    expect(authFailures).toBe(0);
  });

  test("the core's auth-timeout close (4408) is retried", () => {
    const c = make();
    c.start();
    for (let i = 0; i < 4; i++) {
      last().open();
      last().receive({ type: "error", req_id: null, message: "authentication timed out" });
      last().drop(4408);
      untilReconnect();
    }
    expect(authFailures).toBe(0);
    expect(c.status).toBe("connecting");
  });

  test("a core server error (1011) during auth keeps the token and retries", () => {
    const c = make();
    c.start();
    for (let i = 0; i < 4; i++) {
      last().open();
      last().receive({ type: "error", req_id: null, message: "server error while checking the token" });
      last().drop(1011);
      untilReconnect();
    }
    expect(authFailures).toBe(0);
    expect(c.status).toBe("connecting");
  });

  test("an error then a code-less close, three times in a row, is a rejection", () => {
    const c = make();
    c.start();
    for (let i = 0; i < 2; i++) {
      last().open();
      last().receive({ type: "error", req_id: null, message: "unknown token" });
      last().drop(1006);
      expect(c.status).toBe("offline");
      untilReconnect();
    }
    last().open();
    last().receive({ type: "error", req_id: null, message: "unknown token" });
    last().drop(1005);
    expect(authFailures).toBe(1);
    expect(c.status).toBe("unpaired");
  });

  test("a socket stuck connecting is abandoned at the handshake deadline", () => {
    const c = make({ authTimeoutMs: 1000 });
    c.start();
    timers.advance(999);
    expect(c.status).toBe("connecting");
    timers.advance(1);
    expect(c.status).toBe("offline");
    expect(sockets[0]?.closed).not.toBeNull();
    untilReconnect();
    expect(sockets).toHaveLength(2);
    expect(authFailures).toBe(0);
  });

  test("a close before the socket even opened is just offline", () => {
    const c = make();
    c.start();
    last().drop(1006);
    expect(authFailures).toBe(0);
    expect(c.status).toBe("offline");
  });

  test("no welcome within the auth timeout drops the socket and retries", () => {
    make({ authTimeoutMs: 1000 }).start();
    last().open();
    timers.advance(1000);
    expect(last().closed).not.toBeNull();
    untilReconnect();
    expect(sockets).toHaveLength(2);
  });

  test("a revoked client (policy close after welcome) becomes unpaired", () => {
    const c = online();
    last().drop(1008);
    expect(c.status).toBe("unpaired");
    expect(authFailures).toBe(1);
  });
});

describe("requests", () => {
  test("req_ids increase and ack resolves the matching request", async () => {
    const c = online();
    const a = c.send({ type: "unroute", stream_id: "1" });
    const b = c.send({ type: "forget_route", app_id: "spotify" });
    expect(last().sent.slice(1)).toEqual([
      { type: "unroute", stream_id: "1", req_id: 1 },
      { type: "forget_route", app_id: "spotify", req_id: 2 },
    ]);
    let aDone = false;
    void a.then(() => (aDone = true));
    last().receive({ type: "ack", req_id: 2 });
    await b;
    expect(aDone).toBe(false);
    last().receive({ type: "ack", req_id: 1 });
    await a;
    expect(timers.pending).toBe(0); // request timeouts cleared
  });

  test("error rejects with the core's message", async () => {
    const c = online();
    const p = c.send({ type: "route", stream_id: "9", device_ids: ["x"] });
    last().receive({ type: "error", req_id: 1, message: "unknown stream 9" });
    const err = await p.catch((e: unknown) => e);
    expect(err).toBeInstanceOf(CommandError);
    expect(err).toMatchObject({ message: "unknown stream 9", kind: "rejected" });
    // The event still reaches the store.
    expect(events.at(-1)).toEqual({ type: "error", req_id: 1, message: "unknown stream 9" });
  });

  test("unanswered requests time out", async () => {
    const c = online({ requestTimeoutMs: 500 });
    const p = c.send({ type: "set_fallback", device_id: null });
    timers.advance(499);
    let settled = false;
    void p.catch(() => (settled = true));
    await Promise.resolve();
    expect(settled).toBe(false);
    timers.advance(1);
    expect(await p.catch((e: CommandError) => e.kind)).toBe("timeout");
  });

  test("a late ack after timeout is ignored", async () => {
    const c = online({ requestTimeoutMs: 10 });
    const p = c.send({ type: "unroute", stream_id: "1" });
    timers.advance(10);
    await p.catch(() => {});
    last().receive({ type: "ack", req_id: 1 });
    expect(events.at(-1)).toEqual({ type: "ack", req_id: 1 });
  });

  test("pending requests reject when the socket drops", async () => {
    const c = online();
    const p = c.send({ type: "unroute", stream_id: "1" });
    last().drop(1006);
    expect(await p.catch((e: CommandError) => e.kind)).toBe("closed");
    expect(timers.pending).toBe(1); // only the reconnect timer is left
  });

  test("send while offline rejects immediately; post returns false", async () => {
    const c = make();
    c.start();
    expect(await c.send({ type: "create_pairing" }).catch((e: CommandError) => e.kind)).toBe("offline");
    expect(c.post({ type: "create_pairing" })).toBe(false);
  });

  test("post sends an untagged command", () => {
    const c = online();
    expect(c.post({ type: "create_pairing" })).toBe(true);
    expect(last().sent.at(-1)).toEqual({ type: "create_pairing" });
  });
});

describe("reconnect", () => {
  test("backs off exponentially with a cap, and resets after welcome", () => {
    const c = online();
    last().drop(1006);
    expect(c.status).toBe("offline");
    // random = 0.5 -> 75% of the window: 375, 750, 1500 ...
    timers.advance(374);
    expect(sockets).toHaveLength(1);
    timers.advance(1);
    expect(sockets).toHaveLength(2);
    expect(c.status).toBe("connecting");
    last().drop(1006); // never opened
    timers.advance(749);
    expect(sockets).toHaveLength(2);
    timers.advance(1);
    expect(sockets).toHaveLength(3);
    last().open();
    last().receive(welcome);
    expect(c.status).toBe("online");
    last().drop(1006);
    timers.advance(375);
    expect(sockets).toHaveLength(4); // back to the first step
  });

  test("retryNow skips the wait", () => {
    const c = online();
    last().drop(1006);
    c.retryNow();
    expect(sockets).toHaveLength(2);
  });

  test("stop closes the socket and cancels reconnects", () => {
    const c = online();
    c.stop();
    expect(sockets[0]?.closed).toEqual({ code: 1000 });
    expect(c.status).toBe("offline");
    timers.advance(60_000);
    expect(sockets).toHaveLength(1);
  });
});

describe("helpers", () => {
  test("backoffDelay grows, caps and jitters within the upper half", () => {
    expect(backoffDelay(0, () => 0)).toBe(250);
    expect(backoffDelay(0, () => 1)).toBe(500);
    expect(backoffDelay(3, () => 1)).toBe(4000);
    expect(backoffDelay(20, () => 1)).toBe(10_000);
    expect(backoffDelay(20, () => 0)).toBe(5000);
  });

  test("socketUrl follows the page's scheme and host", () => {
    expect(socketUrl({ protocol: "http:", host: "10.0.0.2:47800" })).toBe("ws://10.0.0.2:47800/ws");
    expect(socketUrl({ protocol: "https:", host: "box.local" })).toBe("wss://box.local/ws");
  });

  test("parseEvent accepts only objects with a type", () => {
    expect(parseEvent('{"type":"ack","req_id":1}')).toEqual({ type: "ack", req_id: 1 });
    expect(parseEvent("[]")).toBeNull();
    expect(parseEvent("{")).toBeNull();
    expect(parseEvent(42)).toBeNull();
  });
});
