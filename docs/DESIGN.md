# Boom Box — Visual design

Status: adopted 2026-11-25 (replaces the flat "hi-fi hardware" look of the same day, at the owner's request). Applies to every Boom Box UI: the desktop window, the phone remote, and later the native mobile app.

## Direction: the whole app is an 80s boom box

The window *is* a boom box: a carry handle on top, a plastic body, two big speaker grilles, a radio band with a tuning dial across the top, and a console in the middle where the real controls live: a tape deck for the apps that are playing, a speaker selector for the outputs, and preset memory for saved routes. It should feel like an object you could pick up — skeuomorphic, chunky, a bit of chrome — while staying as quick to use as a plain app.

The design is original: it borrows the vocabulary of 1980s portable stereos (chrome trim, perforated grilles, cassette windows, piano keys, slide faders, analogue VU needles, a glowing dial), not any particular brand's model, logo or styling.

### Two finishes, following the system theme

| | Dark: **black & chrome** | Light: **silver & black** |
| --- | --- | --- |
| Body | black textured plastic, soft top highlight | brushed silver |
| Panels (console, deck, dial) | recessed black | recessed black |
| Trim, knobs, fader caps | chrome | chrome |
| Display (dial window, readouts, toasts) | amber VFD glow | ice-blue VFD glow |
| Needles, dial pointer | red-orange | red-orange |

Both finishes put the controls on recessed black panels, so text contrast is the same in both; the finish changes the body, trim and display colour.

## Tokens

| Token | Black & chrome | Silver & black | Used for |
| --- | --- | --- | --- |
| `--room` | `#0b0b0c` | `#cfd0cc` | behind the boom box |
| `--body` | `#1b1b1e` | `#c9cac6` | the plastic/metal case |
| `--body-hi` | `#2a2a2e` | `#e9eae6` | top highlight of the case |
| `--panel` | `#101012` | `#121214` | recessed console panels |
| `--panel-2` | `#18181b` | `#1b1b1e` | raised parts inside panels (cassette shell, keys) |
| `--rule` | `#2c2c31` | `#2e2e33` | engraved lines on panels |
| `--ink` | `#ece9e2` | `#ece9e2` | text on panels |
| `--ink-2` | `#a9a59b` | `#a9a59b` | secondary text on panels |
| `--body-ink` | `#d8d5cd` | `#1d1d1f` | text printed on the case (badge, section legends) |
| `--vfd` | `#ffb547` | `#7fd8ff` | display text and glow |
| `--accent` | `#ff5a36` | `#ff5a36` | needles, dial pointer, REC-style lamps, focus ring |
| `--lamp-on` | `#5ce27a` | `#5ce27a` | connected / on lamps |
| `--lamp-off` | `#ff4d40` | `#ff4d40` | offline lamps |
| `--chrome` | gradient `#fafafa → #8d8d8d → #eaeaea → #6f6f6f` | same | trim, fader caps, handle |

## Type

- **Body text:** system sans, 15 px; 13 px secondary.
- **Legends** printed on the case and panels: Barlow Condensed 600, uppercase, letter-spaced (`TAPE DECK`, `SPEAKERS`, `MEMORY`).
- **Badge:** `BOOM BOX` in Barlow Condensed 700 italic on a chrome plate, with a small model line (`STEREO RADIO CASSETTE · BBX-1`).
- **Display:** JetBrains Mono in the `--vfd` colour with a soft glow, for the dial window, readouts, volume numbers and toasts.
- **Cassette labels:** Permanent Marker (hand-written) for the app name on each tape.

All fonts are bundled (`@fontsource`, OFL/Apache), never loaded from a CDN.

## Anatomy

- **Handle:** chrome bar with two mounts above the body. Decorative.
- **Beta sticker:** a small red-orange sticker, slightly askew, next to the name plate: `BETA` over the version (`v0.10.0`, from the build). Visible at every width; it goes away at 1.0.
- **Maker's plate:** at the foot of the case, `BUILT BY @aacronicer ↗ · WITH CLAUDE`; the handle links to the author's GitHub (a new tab on phones and browsers; the system browser from the desktop app, which allows only that address). At least 44 px tall.
- **Radio band (top of the body):** badge on the left; the **dial window** in the middle — a glass strip with an FM scale (88–108) and a red pointer, showing the server name and status (`ON AIR` lamp when connected, blinking when reconnecting); the **PAIR PHONE** piano key on the right.
- **Speakers:** on wide screens (≥ 1024 px) two grille cabinets stand left and right of the console, as tall as it: a tweeter over a big woofer at the top and a second woofer at the bottom. On narrower screens a woofer flanks each VU meter in one grille strip at the top, and a plain grille strip closes off the bottom. A driver's chrome rim is 5% of its own width.
- **VU meters:** two analogue needle meters (L/R) on a recessed meter bridge at the top of the console, with a `STEREO` lamp between them that lights while anything plays. The needles show the live output level of each side (see Motion). Still decorative for accessibility: they carry no information a screen reader needs.
- **Tape deck (sources):** each playing app gets its own **cassette deck**, laid out like the twin decks of an 80s boom box: **at most two per row**, filling the row — two side by side when the panel is ≥ 544 px wide, one per row below that. A deck alone on its row (the last of an odd count, or a single app) spans the whole row, and once a deck is ≥ 576 px wide it puts the door on the left and the keys, volume and outputs on the right, so no half of a row is ever left empty. Top to bottom:
  - the bezel: `DECK A`, `DECK B`… printed on it, with a lamp and `PLAY` / `PAUSE` (`LIVE` for apps without media controls);
  - the **door**: smoked plastic in a thin chrome frame, with the tape behind it — hand-written label (app name), track line, two colour stripes picked per app, reels that turn while it plays. The tape is the drag handle;
  - the **key row**, full width under the door: `REW` · `PLAY`/`PAUSE` · `FF` · `ROUTE`, names printed on the deck above each key, keys side by side in one recessed slot. Apps without media controls keep the transport keys, disabled;
  - the `VOL` slot (fader + readout), then `OUT` with the speakers it plays on as lamp tags (and a reset key once a route is saved).
- **Several tabs of one app** (browser tabs are separate streams on Linux): each is its own deck with its tab title. The speaker selector then starts with two latching keys, **ONLY THIS TAB** (default) and **ALL N TABS**; a tab routed on its own shows *THIS TAB ONLY* in the OUT row and a reset key that makes it follow its app again. Play keys on tabs that don't own the browser's media session are disabled, with a tooltip saying why. Dropping a tape on a speaker routes only that tab too.
- **Speaker selector (outputs):** each connected device is a row with a mini grille badge (kind icon in the middle), name, VFD readout (`BT · 145 MS · DEFAULT`), its own `VOL` slot (the same one the tapes use), a latching `FALLBACK` key with a lamp, and the apps playing on it (`FROM`). When the console is wide enough (container ≥ 672 px) name, volume and fallback share one line.
- **Memory (saved routes):** preset rows, `Spotify → Speakers + Boult`, with a `CLEAR` key. Empty, it shows `NO PRESETS` in the display colour, like the other empty panels.

### Layout widths

- The boom box is at most 1280 px wide, growing to 1760 px on screens ≥ 1536 px, where the tape deck and the speaker selector sit side by side.
- Rows inside a panel lay out by the **panel's own width**, never the window's (container queries): the deck grid has one or two columns (≥ 544 px), a lone last deck spans both, and a deck ≥ 576 px wide goes side by side inside; a speaker row puts name, volume and fallback on one line when its panel is ≥ 672 px wide (container query).
- Checked at 360 – 1920 px: no control may overlap another or poke out of its panel.

## Controls

- **Piano keys:** like the tape keys of an 80s boom box: a brushed-aluminium top with the legend printed in black (Barlow Condensed 700), and a darker front lip showing below it. Pressed keys travel down 3 px into the case and hide the lip; latching keys (fallback) stay down and light their lamp. The main key (PLAY, a dialog's action) has a red-orange band across its top, like a REC key. Transport keys sit side by side in a **key bank**, a recessed black slot. Close/dismiss keys stay flat (no aluminium). At least 44 × 44 px.
- **Fader:** a native `<input type=range>` drawn as a dark slot with tick marks and a chrome cap with a grip line. Keyboard and screen readers keep working. A 3-digit VFD readout (`079`) sits next to it.
- **Lamps:** small round lamps; colour is never the only signal (text equivalents for connected/offline/playing/on).
- **Focus:** 2 px `--accent` ring, always visible.

## Website

`site/` (GitHub Pages) is drawn as the same boom box: handle, case, the radio band with the name plate and BETA sticker, speaker cabinets either side of the console (a grille strip on narrow screens), and the dial window showing the tagline. The install panel picks the visitor's OS with piano keys (a tablist) and shows the one-line command in display glass with a COPY main key. Features are cassettes with hand-written labels; the maker's plate closes the case. Same tokens, fonts (copied from the app's `@fontsource` packages, never a CDN), 44 px targets, AA contrast, and no sideways scroll from 360 px; checked in both finishes.

## Phone remote

- **Pair phone dialog** (desktop): under the title, a Wi-Fi note (*the phone must be on the same Wi-Fi*; a red one if the computer has no network at all); if a firewall blocks or may block phones, a red note with **ALLOW PHONES ON THIS NETWORK** (desktop window only; the OS asks for the password); after a phone pairs, a green note *“iPhone · Safari is paired”* and a fresh code for its home-screen app.
- **Get the Boom Box app** (phone, right after pairing in the browser): numbered steps for this phone (iOS: Share → Add to Home Screen, open it, Scan QR the new code, because iOS home-screen apps have their own storage; Android: menu → Add to Home screen, already connected), an INSTALL key where the browser offers one, DONE, and *Keep using the browser*.
- **Pairing screen** (not paired yet): in a browser tab, the two camera steps first; then (first thing in the home-screen app) **CONNECT TO <COMPUTER>**: the computer asks *Let this phone in?* and the phone shows a blinking *WAITING FOR <COMPUTER>* strip with a countdown and CANCEL. Under it, **TYPE CODE** (a display-glass box for the 6 digits, shown spaced as `048 213`, with PAIR) and **SCAN QR** (photo).
- **Let this phone in?** (any paired screen, when a device asks): who and from which address, DENY (focused) and ALLOW (main key); closing it just hides it until it expires.
- **6-digit code** under the QR in the Pair phone dialog: large display digits, `808 795`. (main key, red band) for a phone that already has Boom Box on its home screen: it opens the camera, reads the code from the photo and pairs without leaving the app.
- **Link lost** strip: on touch screens it carries a **NEW CODE** key, for when the computer moved to another address.
- **Install tip** (phones in a browser tab, until installed or dismissed): a display-glass strip, `PUT BOOM BOX ON YOUR HOME SCREEN`, with an INSTALL key where the browser offers one, otherwise where Add to Home Screen is on that phone; a ✕ key hides it for good.
- Home-screen icon: the boom box mark, full-bleed PNG for iOS (180 px) and Android maskable (512 px).

## Dialogs

Panels slide up from the bottom on phones and open centred on desktop, styled as a removable console module: black panel, chrome edge, legend on top. The device picker is a **speaker selector** of latching keys; the pairing sheet shows the QR on a paper label and the link in the display.

## Motion

Everything that moves is live, always on (there is no FX switch):

- **VU needles follow the real output level**, left and right, from the core's `levels` events (~20 per second, RMS like a real VU meter). The scale runs from −50 dBFS (rest) to −3 dBFS (pinned); film dialogue swings around the middle, music reaches the red at about −15 dBFS. Silence lets them fall back to rest.
- A cassette's reels turn while its app plays.
- The dial pointer sweeps only while (re)connecting.
- The desktop window runs in WebKitGTK, which on many Linux machines composites on the CPU. So decoration **pauses while a fader is being dragged** (the drag gets every frame) and **while the window is hidden** (the page also stops asking for levels); everything stops under `prefers-reduced-motion`. Measured in WebKitGTK with two tapes playing: ~15% of one core at 1280 px and 1920 px (an earlier version that looped CSS animations cost 107%).
- Needles are moved directly from `lib/levels` (no React render) with a short `transform` transition for inertia. Moving parts are HTML boxes animated with `transform` on their own layers; never animate SVG children, layout properties or large gradients.

## Accessibility

Measured: on the black panels `--ink` ≥ 14:1, `--ink-2` ≥ 7:1, display colours ≥ 10:1, `--accent` ≥ 5.7:1; text printed on the case uses `--body-ink` (≥ 10:1 on `--body` in both finishes). Decoration (grilles, handle, VU meters, reels) is `aria-hidden`. Touch targets ≥ 44 px; no sideways scrolling at 360 px.
