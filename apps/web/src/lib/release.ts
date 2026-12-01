// SPDX-License-Identifier: Apache-2.0
// What this build is: the version and its stage, shown on the case.

/** The release version, e.g. "0.10.0" (`__APP_VERSION__`, from package.json). */
export const VERSION: string = typeof __APP_VERSION__ === "string" ? __APP_VERSION__ : "dev";

/** Boom Box is in beta until 1.0. */
export const STAGE = "Beta";

/** Who built it, and where to find them. */
export const AUTHOR = { handle: "aacronicer", url: "https://github.com/aacronicer" } as const;

/** "v0.10.0", or "dev" when run without a build. */
export function versionLabel(version: string = VERSION): string {
  return /^\d/.test(version) ? `v${version}` : version;
}
