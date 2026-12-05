// Implements [PROF-EXPORT]. See docs/specs/LSP-PROFILER-SPEC.md
/**
 * Server-driven artifact opening through `lspProfiler/openArtifact`
 * (`window/showDocument`). Pure — no `vscode` import — so unit tests exercise
 * capability gating and fallback directly.
 */

import type { LanguageClient } from "vscode-languageclient/node";
import { lsp } from "./ids";
import { executeServerCommand } from "./server-command";
import type { OpenArtifactParams, OpenArtifactResult } from "./wire-generated";

let clientReader: (() => LanguageClient | undefined) | null = null;

/** Install the live client reader used by `openArtifactOrFallback`. */
export function bindArtifactClient(reader: (() => LanguageClient | undefined) | null): void {
  clientReader = reader;
}

/** Whether `client` is running and advertises the `openArtifact` server command. */
export function supportsOpenArtifact(client: LanguageClient | undefined): client is LanguageClient {
  if (client === undefined || !client.isRunning()) {
    return false;
  }
  const commands = client.initializeResult?.capabilities.executeCommandProvider?.commands ?? [];
  return commands.includes(lsp("openArtifact"));
}

/**
 * Ask the server to open `path` via `window/showDocument`; returns `true` when
 * the server confirmed it opened, or `false` when the host should fall back.
 */
export async function requestOpenArtifact(
  client: LanguageClient | undefined,
  path: string,
  external?: boolean,
): Promise<boolean> {
  if (!supportsOpenArtifact(client)) {
    return false;
  }
  const params: OpenArtifactParams = external === undefined ? { path } : { path, external };
  const reply = await executeServerCommand<OpenArtifactResult>(client, lsp("openArtifact"), params);
  return reply?.opened === true;
}

/**
 * Open `path` through the server's `openArtifact` (`window/showDocument`)
 * command when supported; otherwise run `fallback` locally ([PROF-EXPORT]).
 */
export async function openArtifactOrFallback(
  path: string,
  external: boolean,
  fallback: () => void | Promise<void>,
): Promise<void> {
  try {
    if (await requestOpenArtifact(clientReader?.(), path, external)) {
      return;
    }
  } catch {
    // Fall through to the local viewer if the server command rejects.
  }
  await fallback();
}
