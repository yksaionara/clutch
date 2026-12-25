// Clutch phone relay. Your phone talks to this worker, and this worker passes the request down a
// connection your PC keeps open. Nothing is stored here: clips stream through and are gone.
//
//   GET /connect/:room       PC: opens the WebSocket that requests arrive on
//   POST /reply/:room/:id    PC: answers one request, with the file as the body
//   GET /lib/:token/...      phone: the page, the list and the clips
//
// :room is the SHA-256 of the phone's token, so every code has its own room and a wrong code
// finds nobody there. The PC proves itself with a key whose SHA-256 is OWNER, set when you
// deploy; the phone never sees that key.
import { DurableObject } from "cloudflare:workers";

export interface Env {
  RELAY: DurableObjectNamespace<Relay>;
  OWNER: string;
}

/** Cloudflare refuses request bodies over 100 MB, so big files come from the PC in pieces. */
const PIECE = 48 * 1024 * 1024;
const PATIENCE = 180_000;

const sha256 = async (s: string) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s))), (b) => b.toString(16).padStart(2, "0")).join("");
const plain = (text: string, status: number) => new Response(text, { status, headers: { "cache-control": "no-store" } });

interface Answer {
  status: number;
  headers: Headers;
  body: ReadableStream;
  /** Lets the PC's upload finish. */
  done: () => void;
}

export class Relay extends DurableObject<Env> {
  private waiting = new Map<string, (a: Answer) => void>();

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Answered without waking this object up, so an idle PC costs nothing.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const [kind, , id] = url.pathname.split("/").filter(Boolean);
    if (kind === "connect") {
      for (const old of this.ctx.getWebSockets()) old.close(1000, "replaced");
      const { 0: client, 1: server } = new WebSocketPair();
      this.ctx.acceptWebSocket(server);
      return new Response(null, { status: 101, webSocket: client });
    }
    if (kind === "reply") return this.reply(req, id);
    return this.phone(req, url);
  }

  webSocketClose(ws: WebSocket) {
    ws.close();
  }

  private reply(req: Request, id: string): Response | Promise<Response> {
    const take = this.waiting.get(id);
    if (!take) return plain("too late", 410);
    this.waiting.delete(id);
    return new Promise((resolve) => {
      take({
        status: Number(req.headers.get("x-status")) || 502,
        headers: new Headers(JSON.parse(req.headers.get("x-headers") || "{}")),
        body: req.body ?? new Response("").body!,
        done: () => resolve(plain("ok", 200)),
      });
    });
  }

  private ask(req: Request, url: URL, range?: string): Promise<Answer> {
    const pc = this.ctx.getWebSockets().find((ws) => ws.readyState === WebSocket.OPEN);
    if (!pc) throw new Error("offline");
    const id = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        reject(new Error("offline"));
      }, PATIENCE);
      this.waiting.set(id, (a) => {
        clearTimeout(timer);
        resolve(a);
      });
      pc.send(JSON.stringify({ id, method: req.method, path: url.pathname + url.search, range }));
    });
  }

  private async phone(req: Request, url: URL): Promise<Response> {
    const asked = req.headers.get("range")?.match(/^bytes=(\d+)-(\d*)$/);
    const isFile = req.method === "GET" && /\/(video|download)$/.test(url.pathname);
    const start = asked ? Number(asked[1]) : 0;
    const last = asked?.[2] ? Number(asked[2]) : Infinity;
    const piece = (from: number, to: number) => `bytes=${from}-${Math.min(to, from + PIECE - 1)}`;

    let a: Answer;
    try {
      a = await this.ask(req, url, isFile ? piece(start, last) : undefined);
    } catch {
      return offline(url);
    }
    const total = Number(a.headers.get("content-range")?.split("/")[1]);
    if (a.status !== 206 || !total) {
      const { readable, writable } = new IdentityTransformStream();
      this.ctx.waitUntil(a.body.pipeTo(writable).catch(() => {}).finally(a.done));
      return new Response([204, 304].includes(a.status) ? null : readable, { status: a.status, headers: a.headers });
    }

    const end = Math.min(last, total - 1);
    const headers = new Headers(a.headers);
    headers.delete("content-length");
    if (asked) headers.set("content-range", `bytes ${start}-${end}/${total}`);
    else headers.delete("content-range");
    const { readable, writable } = new FixedLengthStream(end - start + 1);
    this.ctx.waitUntil(
      (async () => {
        let at = start;
        for (let part = a; ; part = await this.ask(req, url, piece(at, end))) {
          try {
            if (part.status !== 206) throw new Error("the PC stopped");
            await part.body.pipeTo(writable, { preventClose: true });
          } finally {
            part.done();
          }
          at += PIECE;
          if (at > end) return writable.close();
        }
      })().catch((e) => writable.abort(e).catch(() => {})),
    );
    return new Response(readable, { status: asked ? 206 : 200, headers });
  }
}

function offline(url: URL): Response {
  if (url.pathname.split("/").filter(Boolean).length > 2) return plain("offline", 503);
  return new Response(
    `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Clutch</title><style>html{color-scheme:dark;background:#000;color:#fff;font:17px/1.5 -apple-system,"Segoe UI",Roboto,sans-serif}body{min-height:90vh;margin:0;padding:24px;display:grid;place-content:center;text-align:center}h1{margin:0 0 8px;font-size:26px}p{margin:0 0 24px;color:#aaa;max-width:340px}button{height:52px;border:0;border-radius:16px;background:#ffb239;color:#0a0a0a;font:inherit;font-weight:700}</style><h1>Your PC isn't online</h1><p>Turn it on and make sure Clutch is running. If you made a new code in Clutch, scan that one.</p><button onclick="location.reload()">Try again</button></html>`,
    { status: 503, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" } },
  );
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    const [kind, name] = url.pathname.split("/").filter(Boolean);
    const room = (hash: string) => env.RELAY.get(env.RELAY.idFromName(hash));
    if (kind === "connect" || kind === "reply") {
      const key = (req.headers.get("authorization") ?? "").replace(/^Bearer /, "");
      if (!env.OWNER || (await sha256(key)) !== env.OWNER) return plain("wrong key", 401);
      if (!/^[0-9a-f]{64}$/.test(name ?? "")) return plain("bad room", 400);
      if (kind === "connect" && req.headers.get("upgrade") !== "websocket") return plain("expected a WebSocket", 426);
      return room(name).fetch(req);
    }
    if (kind === "lib" && /^[A-Za-z0-9]{32}$/.test(name ?? "") && (req.method === "GET" || req.method === "HEAD")) return room(await sha256(name)).fetch(req);
    return plain("Not found", 404);
  },
};
