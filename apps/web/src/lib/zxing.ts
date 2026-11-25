// SPDX-License-Identifier: Apache-2.0
// zxing (zxing-cpp compiled to WebAssembly): the QR reader behind most
// scanner apps, much better than jsQR at real photos of screens (glare,
// moiré, blur, angles). Imported only when someone scans. The .wasm file is
// served by the computer itself; the library's default would fetch it from a
// public CDN, which a phone on a home network shouldn't depend on.

import { prepareZXingModule, readBarcodes } from "zxing-wasm/reader";
import wasmUrl from "zxing-wasm/reader/zxing_reader.wasm?url";

prepareZXingModule({
  overrides: {
    locateFile: (path: string, prefix: string) => (path.endsWith(".wasm") ? wasmUrl : prefix + path),
  },
});

/** The first QR code's text in the image, or `null`. */
export async function readQr(image: ImageData): Promise<string | null> {
  const results = await readBarcodes(image, {
    formats: ["QRCode"],
    tryHarder: true,
    tryRotate: true,
    tryInvert: true,
    tryDownscale: true,
    maxNumberOfSymbols: 1,
  });
  return results.find((r) => r.isValid && r.text)?.text ?? null;
}
