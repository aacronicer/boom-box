// SPDX-License-Identifier: Apache-2.0
// SCAN QR: for a phone that already has Boom Box installed. Opens the camera,
// reads the pairing QR from the photo and pairs (or switches computers)
// without leaving the app. See lib/scan.ts for why it is a photo, not a live view.

import { useRef, useState } from "react";

import { pairFromScan } from "../lib/client";
import { decodeQrFromImage, parsePairingLink } from "../lib/scan";
import { useApp } from "../store";
import { QrIcon } from "./Icons";

export function ScanKey({ className = "", label = "Scan QR" }: { className?: string; label?: string }) {
  const input = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);

  const onPhoto = async (file: File | undefined) => {
    if (!file) return;
    setBusy(true);
    try {
      const text = await decodeQrFromImage(file).catch(() => null);
      if (text === null) {
        useApp.getState().toast("warning", "No QR code in that photo. Try again, closer and straight on.");
        return;
      }
      const target = parsePairingLink(text, window.location.origin);
      if (!target) {
        useApp.getState().toast("warning", "That QR code isn't from Boom Box. Use the one from Pair phone on your computer.");
        return;
      }
      await pairFromScan(target);
    } finally {
      setBusy(false);
      // Let the same photo be picked again after a failure.
      if (input.current) input.current.value = "";
    }
  };

  return (
    <>
      <button type="button" className={`key ${className}`} disabled={busy} onClick={() => input.current?.click()}>
        <QrIcon size={18} />
        {busy ? "Reading…" : label}
      </button>
      <input
        ref={input}
        type="file"
        accept="image/*"
        capture="environment"
        className="sr-only"
        tabIndex={-1}
        aria-hidden="true"
        onChange={(e) => void onPhoto(e.currentTarget.files?.[0])}
      />
    </>
  );
}
