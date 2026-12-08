// Minimal plugin-facing API for M2.
//
// The runtime is a single generated file on purpose: bootstrap captures the
// private ops before `Deno` is removed, and only `wshort:api` may be imported by
// plugins. Internal helpers stay inside this module.

/**
 * @typedef {Object} RpcRequest
 * @property {string} method
 * @property {string} params JSON text.
 */

/**
 * @typedef {Object} RpcError
 * @property {string} code
 * @property {string} message
 * @property {unknown} [data]
 */

/**
 * @typedef {Object} RpcResponse
 * @property {boolean} ok
 * @property {unknown} [result]
 * @property {RpcError} [error]
 */

/**
 * @typedef {Object} RuntimeOps
 * @property {(request: RpcRequest) => Promise<RpcResponse>} op_wshort_rpc
 * @property {(level: number, message: string) => void} op_wshort_log
 */

// Capture primordials before plugin code runs. A plugin can still pollute its
// own isolate, but it cannot change how the bridge checks response envelopes.
const JSON_ = JSON;
const Object_ = Object;
const Promise_ = Promise;
const Error_ = Error;
const TypeError_ = TypeError;
const Set_ = Set;
const hasOwn = Object.hasOwn;
const stringify = JSON.stringify;
const freeze = Object.freeze;
const MAX_PARAMS_BYTES = 256 * 1024;

export class WshortError extends Error_ {
  /**
   * @param {string} code
   * @param {string} message
   * @param {boolean} [retryable]
   * @param {unknown} [data]
   */
  constructor(code, message, retryable = false, data = undefined) {
    super(message);
    this.name = "WshortError";
    this.code = code;
    this.retryable = retryable;
    if (data !== undefined) {
      this.data = data;
    }
  }
}
freeze(WshortError.prototype);

/**
 * @param {RuntimeOps} runtimeOps
 */
function createApi(runtimeOps) {
  function format(args) {
    return args
      .map((value) => {
        try {
          return typeof value === "string" ? value : stringify(value);
        } catch (_) {
          return String(value);
        }
      })
      .join(" ");
  }

  function emitLog(level, args) {
    runtimeOps.op_wshort_log(level, format(args));
  }

  const consoleObject = freeze({
    log: (...args) => emitLog(0, args),
    info: (...args) => emitLog(0, args),
    debug: (...args) => emitLog(0, args),
    warn: (...args) => emitLog(1, args),
    error: (...args) => emitLog(2, args),
  });

  try {
    Object_.defineProperty(globalThis, "console", {
      value: consoleObject,
      configurable: true,
      writable: false,
    });
  } catch (_) {
    // A non-configurable host console is acceptable; the API still works.
  }

  if (typeof globalThis.queueMicrotask === "undefined") {
    globalThis.queueMicrotask = (callback) => {
      Promise_.resolve().then(() => callback());
    };
  }

  /**
   * Snapshot parameters exactly once and send JSON text to Rust.
   *
   * JSON.stringify silently drops function and symbol properties, so the
   * replacer rejects them explicitly. BigInt and cycles also fail clearly.
   *
   * @param {unknown} params
   * @returns {string}
   */
  function serializeParams(params) {
    if (typeof params === "undefined") {
      return "null";
    }

    const seen = new Set_();
    let text;
    try {
      text = stringify(params, (_key, value) => {
        const type = typeof value;
        if (type === "function" || type === "symbol") {
          throw new TypeError_("params cannot contain " + type);
        }
        if (type === "bigint") {
          throw new TypeError_("params cannot contain bigint");
        }
        if (value !== null && type === "object") {
          if (seen.has(value)) {
            throw new TypeError_("params cannot be cyclic");
          }
          seen.add(value);
        }
        return value;
      });
    } catch (error) {
      if (error instanceof TypeError_) {
        throw error;
      }
      throw new TypeError_("params must be JSON serializable");
    }

    if (typeof text !== "string") {
      throw new TypeError_("params must be JSON serializable");
    }
    if (text.length > MAX_PARAMS_BYTES) {
      throw new TypeError_("params exceed the 256 KiB limit");
    }
    return text;
  }

  /**
   * Call a host method.
   *
   * @param {string} method Non-empty host method name.
   * @param {unknown} [params] JSON-serializable parameters.
   * @returns {Promise<unknown>} Host result.
   * @throws {TypeError} If method or params are invalid.
   * @throws {WshortError} If the host returns an error.
   */
  async function invoke(method, params = {}) {
    if (typeof method !== "string" || method.length === 0) {
      throw new TypeError_("wshort:api invoke() requires a non-empty method name");
    }

    const paramsText = serializeParams(params);
    const response = await runtimeOps.op_wshort_rpc({
      method,
      params: paramsText,
    });

    if (response && response.ok === true) {
      return response.result;
    }

    const info = response && hasOwn(response, "error") ? response.error : null;
    const code = info && typeof info.code === "string" ? info.code : "WSH-RT-0501";
    const message =
      info && typeof info.message === "string"
        ? info.message
        : "host call failed without an error envelope";
    const retryable = code === "WSH-RT-0505";

    throw new WshortError(code, message, retryable, info ? info.data : undefined);
  }

  return freeze({ invoke, WshortError });
}

const api = createApi(Deno.core.ops);
const invoke = api.invoke;

export { invoke };
export default api;
