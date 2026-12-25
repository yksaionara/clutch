# Your clips on your phone, from anywhere

On your Wi-Fi the phone page needs no setup (Clutch → **Phone** → **At home**). To use it on
mobile data or somewhere else, put a small relay on your own free Cloudflare account.

- **Free**: it fits Cloudflare's free Workers plan. No card and no R2 storage needed.
- **Nothing is stored**: clips stream from your PC, through the relay, to your phone.
- **No open ports**: your PC connects out to Cloudflare. Your router isn't touched.
- **Your PC has to be on**, with Clutch running.

## Setup (about 5 minutes, once)

1. Make a free account at https://dash.cloudflare.com and install Node.js 20 or newer.
2. Download this repository (Code → Download ZIP) and open a terminal in `cloud/phone`:

   ```powershell
   npm install
   npx wrangler login
   ```

3. In Clutch open **Phone → Anywhere**, copy the command shown there and run it. It looks like
   this, with a code that belongs to your PC:

   ```powershell
   npx wrangler deploy --var OWNER:3f0c…
   ```

4. Paste the address it prints (`https://clutch-phone.<you>.workers.dev`) into Clutch, press
   **Connect**, and scan the code with your phone.

Run the same command again after reinstalling Windows or to connect another PC.

## Good to know

- Clips play as a 720p copy (about 5 Mbps) that your PC makes the first time you open one, which
  takes a few seconds. Saving or sharing always gives you the original file. Recordings over 10
  minutes are sent as they are.
- Speed depends on the upload speed at home.
- While you're in a game it pauses so it can't slow your match down, unless Competitive mode is
  off and uploads during games are allowed in Settings → Uploads.

## Who can see my clips?

Anyone with the link from the code, so don't post it. **New code…** in Clutch disconnects every
phone at once. Visitors can only watch and save; nothing on the PC can be changed.

The link contains a random 190-bit code. The relay only knows its SHA-256. Only your PC can answer
for it: it proves itself with a second key, encrypted with your Windows account, whose SHA-256 is
the `OWNER` value. Cloudflare handles the traffic, so it could technically see it, as with any
website behind Cloudflare.

## Testing it locally

```powershell
npx wrangler dev --local --port 8799 --var OWNER:<your value>
```

Then use `http://127.0.0.1:8799` as the address.
