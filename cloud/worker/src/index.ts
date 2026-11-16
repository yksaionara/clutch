// Clutch share worker: stores clips in your own R2 bucket and serves a clean player page.
//
// Admin API (Authorization: Bearer <ADMIN_TOKEN>), used by the Clutch desktop app:
//   GET    /api/health
//   POST   /api/uploads                         -> start a multipart upload
//   PUT    /api/uploads/:id/parts/:n?upload_id= -> upload one part (<= 95 MB)
//   POST   /api/uploads/:id/complete            -> finish, returns the share URL
//   DELETE /api/uploads/:id?upload_id=          -> abort
//   PUT    /api/uploads/:id/thumb               -> JPEG thumbnail for previews
//   GET    /api/clips                           -> list
//   DELETE /api/clips/:id                       -> revoke + delete
// Public:
//   GET /v/:id (player page), /v/:id/video (Range streaming), /v/:id/thumb.jpg,
//   /v/:id/download, POST /v/:id/unlock (password)

export interface Env {
  CLIPS: R2Bucket;
  ADMIN_TOKEN: string;
}

interface Meta {
  id: string;
  title: string;
  game: string;
  filename: string;
  size: number;
  duration_ms: number;
  width: number;
  height: number;
  content_type: string;
  visibility: "unlisted" | "public" | "private";
  created_at: number;
  expires_at: number | null;
  status: "uploading" | "ready";
  upload_id?: string;
  password?: { salt: string; hash: string } | null;
  has_thumb?: boolean;
}

const VERSION = "0.1.0";
const MAX_PART = 95 * 1024 * 1024;

const json = (data: unknown, status = 200) =>
  new Response(JSON.stringify(data), { status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
const error = (msg: string, status: number) => json({ error: msg }, status);

const enc = new TextEncoder();
const b64 = (buf: ArrayBuffer) => btoa(String.fromCharCode(...new Uint8Array(buf)));
const randomId = (len = 10) => {
  const chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = crypto.getRandomValues(new Uint8Array(len));
  return Array.from(bytes, (b) => chars[b % chars.length]).join("");
};

function timingSafeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let r = 0;
  for (let i = 0; i < a.length; i++) r |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return r === 0;
}

function isAdmin(req: Request, env: Env): boolean {
  const h = req.headers.get("authorization") ?? "";
  const tok = h.startsWith("Bearer ") ? h.slice(7).trim() : "";
  return !!env.ADMIN_TOKEN && env.ADMIN_TOKEN.length >= 16 && timingSafeEqual(tok, env.ADMIN_TOKEN);
}

async function pbkdf2(password: string, salt: string): Promise<string> {
  const key = await crypto.subtle.importKey("raw", enc.encode(password), "PBKDF2", false, ["deriveBits"]);
  const bits = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: enc.encode(salt), iterations: 100_000 }, key, 256);
  return b64(bits);
}

async function hmac(env: Env, data: string): Promise<string> {
  const key = await crypto.subtle.importKey("raw", enc.encode(env.ADMIN_TOKEN), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return b64(await crypto.subtle.sign("HMAC", key, enc.encode(data))).replace(/[+/=]/g, (c) => ({ "+": "-", "/": "_", "=": "" })[c]!);
}

const metaKey = (id: string) => `meta/${id}.json`;
const videoKey = (id: string) => `clips/${id}/video.mp4`;
const thumbKey = (id: string) => `clips/${id}/thumb.jpg`;

async function getMeta(env: Env, id: string): Promise<Meta | null> {
  if (!/^[A-Za-z0-9]{6,20}$/.test(id)) return null;
  const obj = await env.CLIPS.get(metaKey(id));
  return obj ? ((await obj.json()) as Meta) : null;
}
const putMeta = (env: Env, m: Meta) => env.CLIPS.put(metaKey(m.id), JSON.stringify(m), { httpMetadata: { contentType: "application/json" } });

async function deleteClip(env: Env, id: string) {
  await env.CLIPS.delete([videoKey(id), thumbKey(id), metaKey(id)]);
}

const expired = (m: Meta) => m.expires_at !== null && Date.now() > m.expires_at;

/** Viewer access: private needs the admin token (cookie set via ?key=), passwords need an unlock cookie. */
async function canView(req: Request, env: Env, m: Meta): Promise<"ok" | "password" | "private"> {
  const cookies = Object.fromEntries((req.headers.get("cookie") ?? "").split(/;\s*/).filter(Boolean).map((c) => c.split("=") as [string, string]));
  const pass = cookies[`cv_${m.id}`];
  if (m.visibility === "private") {
    if (pass && pass === (await hmac(env, `admin:${m.id}`))) return "ok";
    return "private";
  }
  if (m.password) {
    if (pass && pass === (await hmac(env, `pw:${m.id}:${m.password.hash}`))) return "ok";
    return "password";
  }
  return "ok";
}

// ------------------------------------------------------------------- admin API

async function admin(req: Request, env: Env, url: URL, parts: string[]): Promise<Response> {
  if (!isAdmin(req, env)) return error("unauthorized", 401);
  const m = req.method;

  if (m === "GET" && parts[1] === "health") return json({ name: "Clutch Share", version: VERSION, ok: true });

  if (m === "POST" && parts[1] === "uploads" && parts.length === 2) {
    const b = (await req.json()) as Record<string, any>;
    const id = randomId();
    const days = Number(b.expires_days ?? 0);
    const upload = await env.CLIPS.createMultipartUpload(videoKey(id), {
      httpMetadata: { contentType: String(b.content_type || "video/mp4"), contentDisposition: "inline" },
    });
    let password: Meta["password"] = null;
    if (b.password) {
      const salt = randomId(16);
      password = { salt, hash: await pbkdf2(String(b.password), salt) };
    }
    const vis = ["unlisted", "public", "private"].includes(b.visibility) ? b.visibility : "unlisted";
    const meta: Meta = {
      id,
      title: String(b.title ?? "Clip").slice(0, 200),
      game: String(b.game ?? "").slice(0, 100),
      filename: String(b.filename ?? "clip.mp4").slice(0, 200),
      size: Number(b.size ?? 0),
      duration_ms: Number(b.duration_ms ?? 0),
      width: Number(b.width ?? 0),
      height: Number(b.height ?? 0),
      content_type: String(b.content_type || "video/mp4"),
      visibility: vis,
      created_at: Date.now(),
      expires_at: days > 0 ? Date.now() + days * 86_400_000 : null,
      status: "uploading",
      upload_id: upload.uploadId,
      password,
    };
    await putMeta(env, meta);
    return json({ id, upload_id: upload.uploadId, part_size: 48 * 1024 * 1024 });
  }

  if (parts[1] === "uploads" && parts[2]) {
    const meta = await getMeta(env, parts[2]);
    if (!meta) return error("not found", 404);
    const uploadId = url.searchParams.get("upload_id") ?? meta.upload_id ?? "";
    if (m === "PUT" && parts[3] === "parts" && parts[4]) {
      const n = Number(parts[4]);
      const len = Number(req.headers.get("content-length") ?? 0);
      if (!(n >= 1 && n <= 10000)) return error("bad part number", 400);
      if (len > MAX_PART) return error("part too large", 413);
      const up = env.CLIPS.resumeMultipartUpload(videoKey(meta.id), uploadId);
      const part = await up.uploadPart(n, req.body!);
      return json({ etag: part.etag, part: part.partNumber });
    }
    if (m === "POST" && parts[3] === "complete") {
      const b = (await req.json()) as { upload_id?: string; parts: { part: number; etag: string }[] };
      const up = env.CLIPS.resumeMultipartUpload(videoKey(meta.id), b.upload_id ?? uploadId);
      await up.complete(b.parts.map((p) => ({ partNumber: p.part, etag: p.etag })));
      meta.status = "ready";
      delete meta.upload_id;
      await putMeta(env, meta);
      return json({ id: meta.id, url: `${url.origin}/v/${meta.id}`, expires_at: meta.expires_at });
    }
    if (m === "PUT" && parts[3] === "thumb") {
      await env.CLIPS.put(thumbKey(meta.id), req.body!, { httpMetadata: { contentType: "image/jpeg" } });
      meta.has_thumb = true;
      await putMeta(env, meta);
      return json({ ok: true });
    }
    if (m === "DELETE" && parts.length === 3) {
      try {
        await env.CLIPS.resumeMultipartUpload(videoKey(meta.id), uploadId).abort();
      } catch {}
      await deleteClip(env, meta.id);
      return json({ ok: true });
    }
  }

  if (m === "GET" && parts[1] === "clips") {
    const list = await env.CLIPS.list({ prefix: "meta/", limit: 1000 });
    const metas = await Promise.all(list.objects.map(async (o) => (await (await env.CLIPS.get(o.key))?.json()) as Meta));
    return json(metas.filter(Boolean).map(({ password, upload_id, ...m }) => ({ ...m, protected: !!password, url: `${url.origin}/v/${m.id}` })));
  }

  if (m === "DELETE" && parts[1] === "clips" && parts[2]) {
    await deleteClip(env, parts[2]);
    return json({ ok: true });
  }
  return error("not found", 404);
}

// ------------------------------------------------------------------- viewer

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
const fmtDur = (ms: number) => {
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

function page(title: string, body: string, head = ""): Response {
  return new Response(
    `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover"><meta name="theme-color" content="#0b0b10"><title>${esc(title)}</title>${head}
<style>
:root{--bg:#0b0b10;--card:#15151d;--line:#25252f;--text:#f2f2f7;--dim:#9a9aab;--a:#8b5cf6;--b:#06b6d4}
*{box-sizing:border-box}html,body{margin:0;background:var(--bg);color:var(--text);font:15px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Inter,Roboto,sans-serif}
main{max-width:1100px;margin:0 auto;padding:24px 16px calc(32px + env(safe-area-inset-bottom))}
video{width:100%;max-height:78vh;background:#000;border-radius:16px;display:block}
h1{font-size:22px;margin:16px 0 2px;letter-spacing:-.01em}.meta{color:var(--dim);font-size:14px}
.row{display:flex;gap:10px;flex-wrap:wrap;margin-top:16px}
.btn{display:inline-flex;align-items:center;gap:8px;padding:12px 18px;border-radius:12px;border:1px solid var(--line);background:var(--card);color:var(--text);font:inherit;font-weight:600;text-decoration:none;cursor:pointer}
.btn.p{background:linear-gradient(135deg,var(--a),#6d28d9);border-color:transparent}
.box{max-width:380px;margin:12vh auto;background:var(--card);border:1px solid var(--line);border-radius:18px;padding:24px;text-align:center}
input{width:100%;padding:12px 14px;border-radius:12px;border:1px solid var(--line);background:#101017;color:var(--text);font:inherit;margin:14px 0}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(240px,1fr));gap:16px;margin-top:20px}
.card{background:var(--card);border:1px solid var(--line);border-radius:14px;overflow:hidden;color:inherit;text-decoration:none}
.card img{width:100%;aspect-ratio:16/9;object-fit:cover;display:block;background:#000}.card div{padding:10px 12px}
footer{margin-top:28px;color:#5d5d6e;font-size:12px;text-align:center}
</style></head><body><main>${body}</main></body></html>`,
    { headers: { "content-type": "text/html; charset=utf-8", "x-frame-options": "SAMEORIGIN", "referrer-policy": "no-referrer", "x-content-type-options": "nosniff" } },
  );
}

const notFound = () => {
  const r = page("Not found", `<div class="box"><h1>Clip not found</h1><p class="meta">This link was revoked or never existed.</p></div>`);
  return new Response(r.body, { status: 404, headers: r.headers });
};

async function viewer(req: Request, env: Env, url: URL, parts: string[]): Promise<Response> {
  const id = parts[1] ?? "";
  const meta = await getMeta(env, id);
  if (!meta || meta.status !== "ready") return notFound();
  if (expired(meta)) {
    const r = page("Expired", `<div class="box"><h1>This link has expired</h1><p class="meta">Ask the owner for a new one.</p></div>`);
    return new Response(r.body, { status: 410, headers: r.headers });
  }
  const sub = parts[2] ?? "";

  if (req.method === "POST" && sub === "unlock") {
    const form = await req.formData();
    const pw = String(form.get("password") ?? "");
    const key = String(form.get("key") ?? "");
    let cookie = "";
    if (meta.visibility === "private" && key && timingSafeEqual(key, env.ADMIN_TOKEN)) cookie = await hmac(env, `admin:${meta.id}`);
    else if (meta.password && (await pbkdf2(pw, meta.password.salt)) === meta.password.hash) cookie = await hmac(env, `pw:${meta.id}:${meta.password.hash}`);
    if (!cookie) return Response.redirect(`${url.origin}/v/${meta.id}?wrong=1`, 303);
    return new Response(null, {
      status: 303,
      headers: { location: `${url.origin}/v/${meta.id}`, "set-cookie": `cv_${meta.id}=${cookie}; Path=/v/${meta.id}; Max-Age=86400; HttpOnly; Secure; SameSite=Lax` },
    });
  }

  const access = await canView(req, env, meta);
  if (sub === "thumb.jpg") {
    if (access !== "ok" || !meta.has_thumb) return new Response("", { status: 404 });
    const t = await env.CLIPS.get(thumbKey(meta.id));
    return t ? new Response(t.body, { headers: { "content-type": "image/jpeg", "cache-control": "public, max-age=86400" } }) : new Response("", { status: 404 });
  }
  if (sub === "video" || sub === "download") {
    if (access !== "ok") return new Response("forbidden", { status: 403 });
    const range = req.headers.get("range");
    const obj = await env.CLIPS.get(videoKey(meta.id), range ? { range: req.headers } : undefined);
    if (!obj) return new Response("", { status: 404 });
    const headers = new Headers({
      "content-type": meta.content_type,
      "accept-ranges": "bytes",
      "cache-control": meta.password || meta.visibility === "private" ? "private, max-age=3600" : "public, max-age=86400",
      etag: obj.httpEtag,
    });
    if (sub === "download") headers.set("content-disposition", `attachment; filename="${meta.filename.replace(/[^\w.\- ]/g, "_")}"`);
    const r = (obj as R2ObjectBody).range as { offset?: number; length?: number; suffix?: number } | undefined;
    if (range && r) {
      const offset = r.offset ?? (r.suffix !== undefined ? obj.size - r.suffix : 0);
      const length = r.length ?? obj.size - offset;
      headers.set("content-range", `bytes ${offset}-${offset + length - 1}/${obj.size}`);
      headers.set("content-length", String(length));
      return new Response((obj as R2ObjectBody).body, { status: 206, headers });
    }
    headers.set("content-length", String(obj.size));
    return new Response((obj as R2ObjectBody).body, { headers });
  }

  if (access === "password" || access === "private") {
    const wrong = url.searchParams.get("wrong") ? `<p class="meta" style="color:#fca5a5">That didn't work. Try again.</p>` : "";
    const field = access === "private" ? `<input name="key" type="password" placeholder="Admin token" autofocus>` : `<input name="password" type="password" placeholder="Password" autofocus>`;
    return page("Protected clip", `<form class="box" method="post" action="/v/${meta.id}/unlock"><h1>${access === "private" ? "Private clip" : "Password required"}</h1>${wrong}${field}<button class="btn p" style="width:100%;justify-content:center">Watch</button></form>`);
  }

  const base = `${url.origin}/v/${meta.id}`;
  const desc = [meta.game, fmtDur(meta.duration_ms)].filter(Boolean).join(" · ");
  // Open Graph tags make Discord/Twitter show an inline playable preview.
  const og = meta.password || meta.visibility === "private" ? "" : `
<meta property="og:type" content="video.other"><meta property="og:title" content="${esc(meta.title)}"><meta property="og:description" content="${esc(desc)}">
${meta.has_thumb ? `<meta property="og:image" content="${base}/thumb.jpg">` : ""}
<meta property="og:video" content="${base}/video"><meta property="og:video:secure_url" content="${base}/video"><meta property="og:video:type" content="video/mp4">
<meta property="og:video:width" content="${meta.width || 1920}"><meta property="og:video:height" content="${meta.height || 1080}">
<meta name="twitter:card" content="player"><meta name="twitter:player" content="${base}"><meta name="twitter:player:width" content="${meta.width || 1920}"><meta name="twitter:player:height" content="${meta.height || 1080}">`;
  return page(
    meta.title,
    `<video src="${base}/video" ${meta.has_thumb ? `poster="${base}/thumb.jpg"` : ""} controls autoplay muted playsinline preload="metadata"></video>
<h1>${esc(meta.title)}</h1><div class="meta">${esc(desc)} · ${new Date(meta.created_at).toLocaleDateString("en", { month: "short", day: "numeric", year: "numeric" })}</div>
<div class="row"><a class="btn p" href="${base}/download">Download</a><button class="btn" id="save" hidden>Save to Photos</button><button class="btn" id="copy">Copy link</button></div>
<footer>Shared with Clutch</footer>
<script>
document.getElementById("copy").onclick=async()=>{await navigator.clipboard.writeText(location.href.split("?")[0]);document.getElementById("copy").textContent="Copied"};
const s=document.getElementById("save");
if(navigator.canShare&&navigator.canShare({files:[new File([""],"a.mp4",{type:"video/mp4"})]})&&${meta.size}<300e6){s.hidden=false;s.onclick=async()=>{s.textContent="Preparing…";const b=await (await fetch("${base}/video")).blob();try{await navigator.share({files:[new File([b],${JSON.stringify(meta.filename)},{type:"video/mp4"})]})}catch(e){}s.textContent="Save to Photos"}}
</script>`,
    og,
  );
}

async function home(env: Env, url: URL): Promise<Response> {
  const list = await env.CLIPS.list({ prefix: "meta/", limit: 200 });
  const metas = (await Promise.all(list.objects.map(async (o) => (await (await env.CLIPS.get(o.key))?.json()) as Meta))).filter(
    (m) => m && m.status === "ready" && m.visibility === "public" && !m.password && !expired(m),
  );
  metas.sort((a, b) => b.created_at - a.created_at);
  const cards = metas
    .map((m) => `<a class="card" href="/v/${m.id}">${m.has_thumb ? `<img src="/v/${m.id}/thumb.jpg" loading="lazy" alt="">` : ""}<div><b>${esc(m.title)}</b><div class="meta">${esc(m.game)} · ${fmtDur(m.duration_ms)}</div></div></a>`)
    .join("");
  return page("Clips", `<h1>Clips</h1><div class="meta">${metas.length ? "Public clips" : "Nothing public here yet."}</div><div class="grid">${cards}</div>`);
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    const parts = url.pathname.split("/").filter(Boolean);
    try {
      if (parts[0] === "api") return await admin(req, env, url, parts);
      if (parts[0] === "v") return await viewer(req, env, url, parts);
      if (parts.length === 0) return await home(env, url);
      return notFound();
    } catch (e) {
      return error(`server error: ${(e as Error).message}`, 500);
    }
  },

  async scheduled(_event: ScheduledEvent, env: Env): Promise<void> {
    let cursor: string | undefined;
    do {
      const list = await env.CLIPS.list({ prefix: "meta/", limit: 500, cursor });
      for (const o of list.objects) {
        const m = (await (await env.CLIPS.get(o.key))?.json()) as Meta | undefined;
        const staleUpload = m && m.status === "uploading" && Date.now() - m.created_at > 86_400_000;
        if (m && (expired(m) || staleUpload)) await deleteClip(env, m.id);
      }
      cursor = list.truncated ? list.cursor : undefined;
    } while (cursor);
  },
};
