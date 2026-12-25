# Privacy and security

Clutch records your screen, your games, and possibly your microphone and voice chat. It is built
so that nothing leaves your PC unless you explicitly send it.

## What Clutch does not do

- No telemetry, analytics, crash reporting, or advertising, by default or otherwise.
- No account. Local recording never needs one.
- No automatic uploads. Uploading only happens when you click **Create link**.
- No injection into games, no handles opened to game processes, no interaction with anti-cheat.
- No hidden recording. A tray icon shows the state (red dot = recording a file), and the window
  shows exactly what is being captured and which audio sources are active.

## Network activity

| Feature | When | Destination |
|---|---|---|
| Local API | Always (loopback only) | `127.0.0.1` |
| Update check | When Clutch starts, then every hour outside games; the download when there is a new version | `api.github.com`, `github.com` |
| Clips on your phone | Only while phone access is on, or while you have a single-clip link open | Your LAN (listens on your PC's LAN IP) |
| Clips from anywhere | Only while you have it turned on in Phone > Anywhere | **Your own** Cloudflare Worker |
| Share links | Only when you create, revoke or test a link | **Your own** Cloudflare Worker |
| VALORANT match details | Only if enabled, while a VALORANT clip has none yet | `127.0.0.1` (Riot Client), `pd.<region>.a.pvp.net` (Riot) |
| CS2 / League auto-clip | Only if enabled, while that game runs | `127.0.0.1` (game's local APIs) |

The window's WebView2 runs with background networking and component updates disabled.

## Local API

- Bound to `127.0.0.1` only.
- Every request needs a random 190-bit token generated at each launch, stored in
  `%APPDATA%\Clutch\service.json` (readable only by your Windows account).
- The `Host` header must be `127.0.0.1`/`localhost` with the exact port. This blocks DNS-rebinding
  attacks from malicious web pages.
- CORS is granted only to the Clutch window's origin.

## Clips on your phone

- **Phone access** (off by default) makes the whole library reachable from phones on your network
  while Clutch runs. The address contains a random 190-bit token that stays the same, so a phone
  scans once. "New code" replaces it and disconnects every phone; "Turn off" stops it.
- **Send to phone** shares one clip through its own link, which expires after 30 minutes.
- **Anywhere** (off by default) lets a phone reach the library over the internet through a relay on
  your own Cloudflare account. It has its own link, separate from the Wi-Fi one. Clips pass through
  and are not stored, but anyone with the link can watch them. See PHONE_ANYWHERE.md.
- Without either, the LAN server isn't running.
- It is read-only plain HTTP: someone who has the code, or can read your network's traffic, can
  watch your clips but not change them. Only use it on networks you trust.
- Only clips are reachable, looked up by database ID. File paths are never accepted, so no other
  file on your PC can be requested.
- Responses send `nosniff`, `no-referrer`, `DENY` framing and a restrictive Content Security Policy.
- Windows asks for firewall permission the first time. Allow private networks only.

## VALORANT match details

- Off by default. When on, Clutch reads the Riot Client's lockfile, asks the client on `127.0.0.1` for
  the signed-in account's session, and uses it to read your own match history and match records
  from Riot. It only reads; it never changes anything on the account.
- The session is held in memory for one lookup. It is never saved, logged or shown, and is sent to
  no one but Riot. The region in the address comes from VALORANT's own log file and is accepted only
  if it is a plain region name, so nothing else can be put in its place.
- VALORANT's log is also read for the times rounds ended. The game itself is never touched.
- These are the addresses the game uses, not an official public API. Riot could change or block them.
- Results are stored in the library database on your PC. Players appear by agent, never by name.

## Cloud credentials

- The admin token is encrypted with Windows DPAPI (bound to your user account) and never returned
  by the API or shown in the UI after saving.
- Password-protected links store a PBKDF2-SHA256 hash (100,000 iterations, random salt) and unlock
  with an HMAC-signed, HttpOnly, Secure, path-scoped cookie.

## Audio

- Microphone capture uses the normal Windows permission ("Let desktop apps access your microphone").
- Push-to-talk uses passive raw input, registered only while push-to-talk is enabled. Clutch never
  installs a low-level keyboard hook.
- Voice clipping (off by default) uses the offline Windows speech recognizer with a phrase list
  ("clip that"). It doesn't run unless enabled and doesn't send audio anywhere.

## Files

- Replay-buffer segments are temporary files in `%LOCALAPPDATA%\Clutch\buffer`, deleted as they
  roll out of the window and when Clutch exits; leftovers from a crash are removed at the next start.
- Deleting a clip in Clutch moves it to the Recycle Bin. Automatic cleanup (off by default) deletes
  permanently, and never deletes favorites.
- The uninstaller removes the app, cache, buffer and logs, and asks before removing settings and
  the library database. Your video files are never deleted by the uninstaller.
