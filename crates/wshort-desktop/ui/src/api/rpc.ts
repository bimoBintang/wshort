/** JSON-RPC error object returned by the WShort API. */
export interface RpcError {
  code: number | string;
  message: string;
  data?: unknown;
}

/** JSON-RPC response envelope. */
export interface RpcResponse<T = unknown> {
  jsonrpc: "2.0";
  id: number | string | null;
  result?: T;
  error?: RpcError;
}

type TauriInvoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

declare global {
  interface Window {
    __TAURI__?: { core?: { invoke?: TauriInvoke } };
  }
}

/**
 * Resolve the Tauri invoke function.
 *
 * @returns The invoke function when running inside Tauri.
 */
async function getInvoke(): Promise<TauriInvoke> {
  const direct = window.__TAURI__?.core?.invoke;
  if (direct) return direct;
  // Fallback for environments where @tauri-apps/api package is installed.
  try {
    const spec = "@tauri-apps/api/core";
    const mod = await import(/* @vite-ignore */ spec);
    return (mod as { invoke: TauriInvoke }).invoke;
  } catch {
    throw new Error("Tauri invoke tidak tersedia. Jalankan lewat aplikasi desktop WShort.");
  }
}

/**
 * Destructive methods require a one-time confirmation token from Rust.
 */
function isDestructive(method: string): boolean {
  return method === "config.import" || method === "config.reset" || method === "plugin.uninstall";
}

/**
 * Call a WShort JSON-RPC method through the Tauri bridge.
 *
 * Handles the two-step confirmation flow for destructive actions.
 *
 * @param method - JSON-RPC method name (e.g. "shortcut.list").
 * @param params - Method params object.
 * @returns The RPC result payload.
 * @throws {Error} When the transport fails or the RPC returns an error.
 */
export async function rpc<T = unknown>(method: string, params: unknown = {}): Promise<T> {
  const invoke = await getInvoke();
  const first = await invoke<RpcResponse<T>>("rpc_call", { method, params });
  if (first.error) {
    // Two-step confirmation: Rust issued a token; ask user then retry once.
    if (first.error.code === "WSH-SEC-0705" && isDestructive(method)) {
      const token = (first.error.data as { confirmToken?: string } | undefined)?.confirmToken;
      if (token) {
        const ok = window.confirm(
          `Konfirmasi aksi destruktif: ${method}.\n\nLanjutkan?`
        );
        if (!ok) {
          const err = new Error("Aksi dibatalkan.");
          (err as Error & { code?: number | string }).code = "cancelled";
          throw err;
        }
        const withToken = { ...(params as Record<string, unknown>), confirmToken: token };
        const second = await invoke<RpcResponse<T>>("rpc_call", { method, params: withToken });
        if (second.error) {
          const err = new Error(formatError(second.error));
          (err as Error & { code?: number | string; data?: unknown; traceId?: string }).code = second.error.code;
          (err as Error & { code?: number | string; data?: unknown; traceId?: string }).data = second.error.data;
          throw err;
        }
        return second.result as T;
      }
    }
    const err = new Error(formatError(first.error));
    (err as Error & { code?: number | string; data?: unknown }).code = first.error.code;
    (err as Error & { code?: number | string; data?: unknown }).data = first.error.data;
    throw err;
  }
  return first.result as T;
}

/**
 * Map RPC errors to safe UI text (prefer code-based catalog; avoid leaking raw paths).
 */
function formatError(err: RpcError): string {
  const code = String(err.code ?? "");
  const map: Record<string, string> = {
    "WSH-SEC-0703": "Akses ditolak.",
    "WSH-SEC-0705": "Konfirmasi diperlukan.",
    "WSH-CFG-0201": "Konfigurasi tidak valid.",
    "WSH-SYS-0805": "Fitur belum tersedia pada mode ini.",
    "WSH-SYS-0001": "Terjadi kesalahan internal.",
  };
  const base = map[code] ?? "Permintaan gagal.";
  const trace = (err.data as { traceId?: string } | undefined)?.traceId;
  return trace ? `${base} (${code}) [trace: ${trace}]` : `${base} (${code})`;
}
