// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";

import { askToPair, cleanPin, guessDeviceName, pair, pairRequestAnswer, pairWithPin, pairingCode, tokenFromHash } from "./session";

describe("session", () => {
  test("tokenFromHash", () => {
    expect(tokenFromHash("#token=abc123")).toBe("abc123");
    expect(tokenFromHash("#x=1&token=t")).toBe("t");
    expect(tokenFromHash("#token=")).toBeNull();
    expect(tokenFromHash("")).toBeNull();
  });

  test("pairingCode only on /pair", () => {
    expect(pairingCode({ pathname: "/pair", search: "?code=XYZ", hash: "" })).toBe("XYZ");
    expect(pairingCode({ pathname: "/pair/", search: "?code=XYZ", hash: "" })).toBe("XYZ");
    expect(pairingCode({ pathname: "/", search: "?code=XYZ", hash: "" })).toBeNull();
    expect(pairingCode({ pathname: "/pair", search: "", hash: "" })).toBeNull();
  });

  test("guessDeviceName", () => {
    expect(
      guessDeviceName(
        "Mozilla/5.0 (Linux; Android 14; Pixel 8 Build/AP2A.240805.005) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0 Mobile Safari/537.36",
      ),
    ).toBe("Pixel 8 · Chrome");
    expect(
      guessDeviceName(
        "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0 Mobile Safari/537.36",
      ),
    ).toBe("Android phone · Chrome");
    expect(
      guessDeviceName(
        "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
      ),
    ).toBe("iPhone · Safari");
    expect(guessDeviceName("Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0")).toBe(
      "Linux PC · Firefox",
    );
    expect(guessDeviceName("")).toBe("Web browser");
  });

  test("pair posts the code and name and returns the token", async () => {
    let seen: { url: string; init: RequestInit | undefined } | null = null;
    const fetchImpl = (async (url: string, init?: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ token: "tok", server_name: "desk" }), { status: 200 });
    }) as unknown as typeof fetch;
    expect(await pair("XYZ", "Pixel", fetchImpl)).toEqual({ token: "tok", server_name: "desk" });
    expect(seen).not.toBeNull();
    const s = seen as unknown as { url: string; init: RequestInit };
    expect(s.url).toBe("/pair");
    expect(s.init.method).toBe("POST");
    expect(JSON.parse(s.init.body as string)).toEqual({ code: "XYZ", name: "Pixel" });
  });

  test("pair explains an expired code", async () => {
    const fetchImpl = (async () => new Response("gone", { status: 410 })) as unknown as typeof fetch;
    await expect(pair("old", "x", fetchImpl)).rejects.toThrow(/expired/);
  });

  test("pair explains an unreachable computer", async () => {
    const fetchImpl = (async () => {
      throw new TypeError("network");
    }) as unknown as typeof fetch;
    await expect(pair("c", "x", fetchImpl)).rejects.toThrow(/same Wi-Fi/);
  });

  test("the 6-digit code is posted as digits only", async () => {
    let body: unknown = null;
    const fetchImpl = (async (_url: string, init?: RequestInit) => {
      body = JSON.parse(init?.body as string);
      return new Response(JSON.stringify({ token: "t", server_name: "desk" }), { status: 200 });
    }) as unknown as typeof fetch;
    await pairWithPin("048 213", "iPhone", fetchImpl);
    expect(body).toEqual({ pin: "048213", name: "iPhone" });
    const wrong = (async () => new Response("no", { status: 401 })) as unknown as typeof fetch;
    await expect(pairWithPin("000000", "x", wrong)).rejects.toThrow(/6 digits/);
  });

  test("the code box keeps six digits", () => {
    expect(cleanPin("04 82-13")).toBe("048213");
    expect(cleanPin("1234567")).toBe("123456");
    expect(cleanPin("abc")).toBe("");
  });

  test("asking to pair, then the answers", async () => {
    const ask = (async () => new Response(JSON.stringify({ id: "r1", expires_in_secs: 120 }), { status: 201 })) as unknown as typeof fetch;
    expect(await askToPair("iPhone", ask)).toEqual({ id: "r1", expiresInSecs: 120 });
    const busy = (async () => new Response("", { status: 429 })) as unknown as typeof fetch;
    await expect(askToPair("x", busy)).rejects.toThrow(/in a minute/);

    const answer = (json: object) => (async () => new Response(JSON.stringify(json), { status: 200 })) as unknown as typeof fetch;
    expect(await pairRequestAnswer("r1", answer({ status: "waiting" }))).toEqual({ status: "waiting" });
    expect(await pairRequestAnswer("r1", answer({ status: "denied" }))).toEqual({ status: "denied" });
    expect(await pairRequestAnswer("r1", answer({ status: "approved", token: "t", server_name: "desk" }))).toEqual({
      status: "approved",
      token: "t",
      server_name: "desk",
    });
    await expect(pairRequestAnswer("r1", answer({ status: "approved" }))).rejects.toThrow(/unexpected/);
  });
});
