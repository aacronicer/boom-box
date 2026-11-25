// SPDX-License-Identifier: Apache-2.0
// Putting Boom Box on the phone's home screen (the PWA).
//
// Browsers only offer a real install prompt (`beforeinstallprompt`) on https;
// on the LAN's plain http the user adds it from the browser menu instead, so
// the hint says where that menu item is on their phone.

import { useEffect, useState } from "react";

import { readItem, writeItem } from "./storage";

interface InstallPromptEvent extends Event {
  prompt(): Promise<void>;
  userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

let deferred: InstallPromptEvent | null = null;
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((fn) => fn());

/** Call once at startup, before the browser fires the event. */
export function captureInstallPrompt(win: Window = window): void {
  win.addEventListener("beforeinstallprompt", (e) => {
    e.preventDefault();
    deferred = e as InstallPromptEvent;
    notify();
  });
  win.addEventListener("appinstalled", () => {
    deferred = null;
    dismissInstallHint();
  });
}

export type Platform = "ios" | "android" | "other";

export function platformOf(userAgent: string, maxTouchPoints = 0): Platform {
  // iPadOS reports itself as a Mac; touch points give it away.
  if (/iPhone|iPad|iPod/.test(userAgent) || (/Macintosh/.test(userAgent) && maxTouchPoints > 1)) return "ios";
  if (/Android/.test(userAgent)) return "android";
  return "other";
}

/**
 * What happens after adding to the home screen. iOS gives a home-screen app
 * its own storage, so it starts unpaired and scans a fresh code; Android's
 * shortcut shares the browser's, so it is already connected.
 */
export function afterInstall(platform: Platform): "scan" | "ready" {
  return platform === "ios" ? "scan" : "ready";
}

const HOME_SCREEN_APP = "Home screen app";

/** This device's name for the computer's list; the home-screen app is told apart from the browser. */
export function clientName(browserName: string, installed: boolean): string {
  if (!installed) return browserName;
  const device = browserName.split(" · ")[0] ?? browserName;
  return `${device} · ${HOME_SCREEN_APP}`;
}

/** Whether a paired client's name is a home-screen app (see `clientName`). */
export function isHomeScreenApp(name: string): boolean {
  return name.endsWith(` · ${HOME_SCREEN_APP}`);
}

/** Where "Add to Home Screen" lives in this phone's browser. */
export function installSteps(platform: Platform, userAgent: string): string {
  if (platform === "ios") {
    return /CriOS|FxiOS|EdgiOS/.test(userAgent)
      ? "Tap Share (□↑) in the address bar, then Add to Home Screen."
      : "Tap Share (□↑), then Add to Home Screen.";
  }
  if (platform === "android") {
    return /SamsungBrowser/.test(userAgent)
      ? "Tap the menu (☰), then Add page to › Home screen."
      : "Tap the menu (⋮), then Add to Home screen.";
  }
  return "Use your browser's menu to install this page or add it to your home screen.";
}

const DISMISS_KEY = "boombox.installHint";

export function dismissInstallHint(): void {
  writeItem(DISMISS_KEY, "dismissed");
}

/** Running from the home screen already (standalone), not in a browser tab. */
export function isInstalled(win: Window = window): boolean {
  return (
    win.matchMedia?.("(display-mode: standalone)").matches === true ||
    (win.navigator as Navigator & { standalone?: boolean }).standalone === true
  );
}

/** Whether to show the install hint: a phone, in a browser tab, not dismissed. */
export function shouldOfferInstall(state: { installed: boolean; touch: boolean; dismissed: boolean }): boolean {
  return !state.installed && state.touch && !state.dismissed;
}

/** Right after pairing: a phone, in a browser tab, that hasn't said no. */
export function wantsGetApp(): boolean {
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
  return shouldOfferInstall({ installed: isInstalled(), touch, dismissed: readItem(DISMISS_KEY) === "dismissed" });
}

/** The install hint's state, re-rendered when the browser offers its prompt. */
export function useInstall() {
  const [, bump] = useState(0);
  useEffect(() => {
    const fn = () => bump((n) => n + 1);
    listeners.add(fn);
    return () => void listeners.delete(fn);
  }, []);
  const [dismissed, setDismissed] = useState(() => readItem(DISMISS_KEY) === "dismissed");
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
  return {
    offer: shouldOfferInstall({ installed: isInstalled(), touch, dismissed }),
    canPrompt: deferred !== null,
    platform: platformOf(navigator.userAgent, navigator.maxTouchPoints),
    steps: installSteps(platformOf(navigator.userAgent, navigator.maxTouchPoints), navigator.userAgent),
    prompt: async () => {
      const e = deferred;
      if (!e) return;
      deferred = null;
      await e.prompt();
      const { outcome } = await e.userChoice;
      if (outcome === "accepted") {
        dismissInstallHint();
        setDismissed(true);
      }
      notify();
    },
    dismiss: () => {
      dismissInstallHint();
      setDismissed(true);
    },
  };
}
