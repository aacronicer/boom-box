// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { parsePairingLink } from "./scan";

const HERE = "http://192.168.1.40:47800";

test("a code from this computer pairs in place", () => {
  expect(parsePairingLink(`${HERE}/pair?code=AbC123`, HERE)).toEqual({ kind: "here", code: "AbC123" });
  expect(parsePairingLink(`  ${HERE}/pair/?code=xyz  `, HERE)).toEqual({ kind: "here", code: "xyz" });
});

test("a code from another computer or address opens there", () => {
  expect(parsePairingLink("http://192.168.1.77:47800/pair?code=k9", HERE)).toEqual({
    kind: "elsewhere",
    url: "http://192.168.1.77:47800/pair?code=k9",
    host: "192.168.1.77:47800",
  });
});

test("anything that is not a Boom Box pairing link is ignored", () => {
  for (const text of [
    "",
    "hello",
    "https://example.com/",
    `${HERE}/pair`,
    `${HERE}/pair?code=`,
    `${HERE}/api/info?code=x`,
    "javascript:alert(1)//pair?code=x",
    "file:///pair?code=x",
  ]) {
    expect(parsePairingLink(text, HERE)).toBeNull();
  }
});
