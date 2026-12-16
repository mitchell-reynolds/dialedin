// One command channel and one event stream, over whichever transport exists:
// Tauri IPC inside the desktop app, plain HTTP against dialedin-devserver in a
// browser. The rest of the UI never knows which one it is on.

import type { AppEvent } from "./types";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export class RpcError extends Error {
  code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
  }
}

function toError(e: unknown): RpcError {
  if (e instanceof RpcError) return e;
  if (e && typeof e === "object" && "message" in e) {
    const o = e as { code?: string; message: string };
    return new RpcError(o.code ?? "error", String(o.message));
  }
  return new RpcError("error", String(e));
}

export async function rpc<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke<T>("rpc", { method, params });
    } catch (e) {
      throw toError(e);
    }
  }
  let res: Response;
  try {
    res = await fetch("/rpc", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ method, params }),
    });
  } catch {
    throw new RpcError("network", "dialedin's engine is not reachable.");
  }
  const body = await res.json();
  if (!body.ok) throw toError(body.error);
  return body.result as T;
}

/** Subscribe to engine events. Returns a function that unsubscribes. */
export async function listen(handler: (e: AppEvent) => void): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<AppEvent>("dialedin-event", (ev) => handler(ev.payload));
  }
  const source = new EventSource("/events");
  source.onmessage = (m) => {
    try {
      handler(JSON.parse(m.data) as AppEvent);
    } catch {
      // ignore malformed frames
    }
  };
  return () => source.close();
}
