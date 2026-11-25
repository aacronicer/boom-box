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

/**
 * Sizes (longest side) a photo is tried at, largest first. A phone camera's
 * 12 MP is more than a QR on a screen needs; a smaller copy also smooths the
 * moiré stripes a screen leaves in photos.
 */
const SIDES = [2000, 1100];

interface BarcodeDetectorLike {
  detect(image: ImageBitmapSource): Promise<Array<{ rawValue: string }>>;
}
type BarcodeDetectorCtor = new (opts: { formats: string[] }) => BarcodeDetectorLike;

function pixels(bitmap: ImageBitmap, maxSide: number): ImageData | null {
  const scale = Math.min(1, maxSide / Math.max(bitmap.width, bitmap.height));
  const w = Math.max(1, Math.round(bitmap.width * scale));
  const h = Math.max(1, Math.round(bitmap.height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(bitmap, 0, 0, w, h);
  return ctx.getImageData(0, 0, w, h);
}

/** Finds a QR code in a photo and returns its text, or `null` if there is none. */
export async function decodeQrFromImage(file: Blob): Promise<string | null> {
  const bitmap = await createImageBitmap(file);
  try {
    // The phone's own detector where the browser offers it (fast, good with angles).
    const Detector = (globalThis as { BarcodeDetector?: BarcodeDetectorCtor }).BarcodeDetector;
    if (Detector) {
      try {
        const found = await new Detector({ formats: ["qr_code"] }).detect(bitmap);
        if (found[0]?.rawValue) return found[0].rawValue;
      } catch {
        // Not available here: zxing below.
      }
    }
    const { readQr } = await import("./zxing");
    for (const side of SIDES) {
      const image = pixels(bitmap, side);
      if (!image) return null;
      const text = await readQr(image);
      if (text) return text;
      // Already smaller than the next try: nothing more to gain.
      if (Math.max(bitmap.width, bitmap.height) <= side) break;
    }
    return null;
  } finally {
    bitmap.close();
  }
}
