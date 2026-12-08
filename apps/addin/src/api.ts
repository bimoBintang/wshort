/** JSON-RPC response envelope from wshort-api. */
export interface RpcResponse<T = unknown> {
  jsonrpc: "2.0";
  id: number | string | null;
  result?: T;
  error?: { code: number | string; message: string; data?: unknown };
}

/** Client for the local WShort JSON-RPC API used by the add-in. */
export class WShortApiClient {
  private baseUrl: string;
  private token: string | null = null;
  private nextId = 1;

  /**
   * @param baseUrl - Base URL like http://127.0.0.1:17890
   */
  constructor(baseUrl: string) {
    this.baseUrl = baseUrl.replace(/\/$/, "");
  }

  /** Set bearer token after pairing. */
  setToken(token: string): void {
    this.token = token;
  }

  /** Pair using a 6-digit code shown by the desktop app. */
  async pair(code: string): Promise<string> {
    const res = await fetch(`${this.baseUrl}/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: code.trim() }),
    });
    const body = (await res.json()) as { token?: string; error?: { message?: string } };
    if (!res.ok || !body.token) {
      throw new Error(body.error?.message ?? `Pairing failed (${res.status})`);
    }
    this.token = body.token;
    return body.token;
  }

  /** Call a JSON-RPC method. */
  async call<T = unknown>(method: string, params: unknown = {}): Promise<T> {
    if (!this.token) throw new Error("Belum terhubung. Pairing dulu.");
    const res = await fetch(`${this.baseUrl}/rpc`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${this.token}`,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: this.nextId++,
        method,
        params,
      }),
    });
    const body = (await res.json()) as RpcResponse<T>;
    if (body.error) {
      throw new Error(`${body.error.message} (${String(body.error.code)})`);
    }
    return body.result as T;
  }
}
