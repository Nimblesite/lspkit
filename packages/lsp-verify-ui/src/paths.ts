// Centralized UI path helpers for @nimblesite/lsp-verify-ui. Implements [LSP-VERIFY-PATHS].
// Free of `vscode` imports so unit tests run directly under plain Mocha.

import path from "node:path";

/** Path rules for `platform`, independent of the current host OS. */
export function pathRules(platform: NodeJS.Platform): typeof path.posix {
  return platform === "win32" ? path.win32 : path.posix;
}

/** Normalized comparable path spelling for `platform`. */
export function comparablePath(file: string, platform: NodeJS.Platform = process.platform): string {
  const normalized = pathRules(platform).normalize(file);
  return platform === "win32" ? normalized.toLowerCase() : normalized;
}

/** Base filename of `file` under `platform`'s path rules. */
export function fileNameOf(file: string, platform: NodeJS.Platform = process.platform): string {
  return pathRules(platform).basename(file);
}
