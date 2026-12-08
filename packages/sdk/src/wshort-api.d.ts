/**
 * Ambient module declaration for the host-provided runtime (ADR-0017).
 */

declare module "wshort:api" {
  import type {
    CommandsApi,
    ConfigApi,
    ErrorClass,
    ShortcutsApi,
    WordApi,
    WShortErrorShape,
    WShortEvent,
  } from "./index.js";

  export class WShortError extends Error implements WShortErrorShape {
    readonly name: "WShortError";
    readonly code: string;
    readonly class: ErrorClass;
    readonly retryable: boolean;
    readonly traceId: string;
  }

  export const word: WordApi;
  export const shortcuts: ShortcutsApi;
  export const commands: CommandsApi;
  export const config: ConfigApi;
  export function on(event: WShortEvent["type"], cb: (e: WShortEvent) => void): () => void;
}
