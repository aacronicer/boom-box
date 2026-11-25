// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { afterInstall, clientName, installSteps, isHomeScreenApp, platformOf, shouldOfferInstall } from "./install";

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Version/18.0 Mobile Safari/604.1";
const IPAD = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15";
const PIXEL = "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36";
const SAMSUNG = "Mozilla/5.0 (Linux; Android 14; SM-S911B) AppleWebKit/537.36 SamsungBrowser/26.0 Chrome/122.0 Mobile Safari/537.36";

test("platforms, including iPads that claim to be Macs", () => {
  expect(platformOf(IPHONE)).toBe("ios");
  expect(platformOf(IPAD, 5)).toBe("ios");
  expect(platformOf(IPAD, 0)).toBe("other");
  expect(platformOf(PIXEL)).toBe("android");
});

test("the hint names the right menu", () => {
  expect(installSteps("ios", IPHONE)).toContain("Add to Home Screen");
  expect(installSteps("android", PIXEL)).toContain("(⋮)");
  expect(installSteps("android", SAMSUNG)).toContain("(☰)");
});

test("iPhone home-screen apps start unpaired; Android shortcuts don't", () => {
  expect(afterInstall("ios")).toBe("scan");
  expect(afterInstall("android")).toBe("ready");
});

test("the home-screen app has its own name on the computer", () => {
  expect(clientName("iPhone · Safari", false)).toBe("iPhone · Safari");
  expect(clientName("iPhone · Safari", true)).toBe("iPhone · Home screen app");
  expect(clientName("Android phone", true)).toBe("Android phone · Home screen app");
  expect(isHomeScreenApp(clientName("iPhone · Safari", true))).toBe(true);
  expect(isHomeScreenApp("iPhone · Safari")).toBe(false);
});

test("offered only on a phone, in a browser tab, until dismissed", () => {
  expect(shouldOfferInstall({ installed: false, touch: true, dismissed: false })).toBe(true);
  expect(shouldOfferInstall({ installed: true, touch: true, dismissed: false })).toBe(false);
  expect(shouldOfferInstall({ installed: false, touch: false, dismissed: false })).toBe(false);
  expect(shouldOfferInstall({ installed: false, touch: true, dismissed: true })).toBe(false);
});
