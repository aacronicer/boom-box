// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";

import { guessDeviceName, pair, pairingCode, tokenFromHash } from "./session";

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
});
