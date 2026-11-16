# Cloud share links (optional)

Clutch works fully offline. If you want shareable links that anyone can open in a browser (Discord,
group chats, your phone over mobile data), deploy the open-source **Clutch share worker** to your
own Cloudflare account. Your clips live in your own R2 bucket, never on someone else's server.

**Cost**: Cloudflare's free tier includes 10 GB of R2 storage, free egress, and 100k Worker
requests a day. That's enough for hundreds of clips. Expired links are deleted automatically.

## Setup (about 5 minutes)

1. Create a free Cloudflare account at https://dash.cloudflare.com and enable **R2** (needs a
   payment method on file, but stays free within the limits).
2. Install Node.js 20+, then in a terminal:

   ```powershell
   cd cloud\worker
   npm install
   npx wrangler login
   npx wrangler r2 bucket create clutch-clips
   ```

3. Choose a long random admin token (at least 16 characters, e.g. from a password manager) and
   store it as a secret:

   ```powershell
   npx wrangler secret put ADMIN_TOKEN
   ```

4. Deploy:

   ```powershell
   npx wrangler deploy
   ```

   Wrangler prints your URL, e.g. `https://clutch-share.<you>.workers.dev`. You can attach your
   own domain in the Cloudflare dashboard.

5. In Clutch: **Settings → Sharing** → enable cloud links, paste the worker URL and admin token,
   press **Test**. The token is encrypted with your Windows account (DPAPI) and never shown again.

## Using it

Open a clip → **Share link** → choose who can watch, expiry, and an optional password →
**Create link**. Progress shows on the Share page. Uploads pause while you're in a game (you can
allow in-game uploads in Settings). Copy the link, and that's it.

| Option | Behaviour |
|---|---|
| Anyone with the link (default) | Unguessable URL, Discord shows an inline player |
| Public | Also listed on your worker's home page |
| Only me | Viewers need your admin token |
| Password | PBKDF2-hashed; viewers enter it once (cookie for 24 h); no preview embeds |
| Expiry | Link returns "expired" and the file is deleted by the daily cleanup |
| Revoke | Deletes the uploaded copy immediately (your local file stays) |

On iPhone the link page shows **Save to Photos** (Web Share API), so you can go straight to TikTok.

## Local testing

```powershell
cd cloud\worker
"ADMIN_TOKEN=test-admin-token-0123456789abcdef" | Out-File -Encoding ascii .dev.vars
npx wrangler dev --local
```

Then use `http://127.0.0.1:8787` as the worker URL in Clutch.

## API (for scripting)

All admin calls need `Authorization: Bearer <ADMIN_TOKEN>`.

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/health` | Check credentials |
| POST | `/api/uploads` | Start multipart upload `{filename,size,title,game,visibility,expires_days,password}` |
| PUT | `/api/uploads/:id/parts/:n?upload_id=` | Upload a part (≤ 95 MB; all but the last must be equal size) |
| POST | `/api/uploads/:id/complete` | `{upload_id, parts:[{part,etag}]}` → `{url}` |
| PUT | `/api/uploads/:id/thumb` | JPEG thumbnail |
| GET | `/api/clips` | List |
| DELETE | `/api/clips/:id` | Revoke + delete |

Public: `/v/:id` (player), `/v/:id/video` (Range), `/v/:id/thumb.jpg`, `/v/:id/download`.
