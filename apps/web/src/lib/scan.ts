// SPDX-License-Identifier: Apache-2.0
// Scanning a pairing QR from inside the app (the installed PWA).
//
// The phone talks to the computer over plain http on the LAN, where browsers
// don't allow live camera access (getUserMedia needs https). A file input with
// `capture` still opens the camera: the user takes a photo of the QR and we
// decode it here, so the installed app can pair without leaving itself.

/** What a scanned QR asks for. */
export type ScanTarget =
  /** A code from the computer this app already talks to: pair in place. */
  | { kind: "here"; code: string }
  /** A code from another computer (or this one at a new address): open it there. */
  | { kind: "elsewhere"; url: string; host: string };

/**
 * Reads a Boom Box pairing link (`http://<host>:<port>/pair?code=…`, the
 * desktop's QR). Anything else, e.g. a random website's QR, is `null`.
 */
export function parsePairingLink(text: string, currentOrigin: string): ScanTarget | null {
  let url: URL;
  try {
    url = new URL(text.trim());
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return null;
  if (url.pathname.replace(/\/+$/, "") !== "/pair") return null;
  const code = url.searchParams.get("code")?.trim();
  if (!code) return null;
  if (url.origin === currentOrigin) return { kind: "here", code };
  return { kind: "elsewhere", url: url.href, host: url.host };
}

/** Longest side photos are scaled to before decoding: big enough for a QR on a screen, quick to scan. */
const MAX_SIDE = 1600;

interface BarcodeDetectorLike {
  detect(image: ImageBitmapSource): Promise<Array<{ rawValue: string }>>;
}
type BarcodeDetectorCtor = new (opts: { formats: string[] }) => BarcodeDetectorLike;

/** Finds a QR code in a photo and returns its text, or `null` if there is none. */
export async function decodeQrFromImage(file: Blob): Promise<string | null> {
  const bitmap = await createImageBitmap(file);
  try {
    // The browser's own detector where it exists (fast, handles angles well).
    const Detector = (globalThis as { BarcodeDetector?: BarcodeDetectorCtor }).BarcodeDetector;
    if (Detector) {
      try {
        const found = await new Detector({ formats: ["qr_code"] }).detect(bitmap);
        if (found[0]?.rawValue) return found[0].rawValue;
      } catch {
        // Unsupported format or context: fall back to jsQR.
      }
    }

    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    const w = Math.max(1, Math.round(bitmap.width * scale));
    const h = Math.max(1, Math.round(bitmap.height * scale));
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return null;
    ctx.drawImage(bitmap, 0, 0, w, h);
    const { data } = ctx.getImageData(0, 0, w, h);
    // Loaded only when someone scans, so it never weighs on startup.
    const { default: jsQR } = await import("jsqr");
    // Screens photographed in a dark room can come out inverted; try both.
    return jsQR(data, w, h, { inversionAttempts: "attemptBoth" })?.data ?? null;
  } finally {
    bitmap.close();
  }
}
