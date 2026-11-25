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
- **Radio band (top of the body):** badge on the left; the **dial window** in the middle — a glass strip with an FM scale (88–108) and a red pointer, showing the server name and status (`ON AIR` lamp when connected, blinking when reconnecting); the **PAIR PHONE** piano key on the right.
- **Speakers:** on wide screens (≥ 1024 px) two grille cabinets stand left and right of the console, as tall as it: a tweeter over a big woofer at the top and a second woofer at the bottom. On narrower screens a woofer flanks each VU meter in one grille strip at the top, and a plain grille strip closes off the bottom. A driver's chrome rim is 5% of its own width.
- **VU meters:** two analogue needle meters (L/R) on a recessed meter bridge at the top of the console, with a `STEREO` lamp between them that lights while anything plays. Decorative: the needles stand up while any app plays and rest at zero otherwise (they dance with FX on). They never carry information that isn't elsewhere.
- **Tape deck (sources):** each playing app is a **cassette** in a deck window: shell, hand-written label (app name) with the track line printed below and two colour stripes picked per app (so every tape looks like its own cassette), two reels that turn while it plays, a tape window. Right under the cassette, at its width, sits its volume slot (`VOL`, a slide **fader** and a VFD readout). Beside it (below it on phones): the **key bank** of transport keys (◀◀ ▶/❚❚ ▶▶) with the `ROUTE` key at the far end of the same line, then `OUT` and the speakers it plays on as small lamp tags. An app with no playback controls puts `OUT` and `ROUTE` on one line.
- **Speaker selector (outputs):** each connected device is a row with a mini grille badge (kind icon in the middle), name, VFD readout (`BT · 145 MS · DEFAULT`), its own `VOL` slot (the same one the tapes use), a latching `FALLBACK` key with a lamp, and the apps playing on it (`FROM`). When the console is wide enough (container ≥ 672 px) name, volume and fallback share one line.
- **Memory (saved routes):** preset rows, `Spotify → Speakers + Boult`, with a `CLEAR` key. Empty, it shows `NO PRESETS` in the display colour, like the other empty panels.

### Layout widths

- The boom box is at most 1280 px wide, growing to 1760 px on screens ≥ 1536 px, where the tape deck and the speaker selector sit side by side.
- Rows inside a panel lay out by the **panel's own width** (container queries), never the window's: a tape puts its keys beside the cassette only when the deck is ≥ 768 px wide, otherwise under it at the cassette's width; a speaker row puts name, volume and fallback on one line when its panel is ≥ 672 px wide.
- Checked at 360 – 1920 px: no control may overlap another or poke out of its panel.

## Controls

- **Piano keys:** like the tape keys of an 80s boom box: a brushed-aluminium top with the legend printed in black (Barlow Condensed 700), and a darker front lip showing below it. Pressed keys travel down 3 px into the case and hide the lip; latching keys (FX, fallback) stay down and light their lamp. The main key (PLAY, a dialog's action) has a red-orange band across its top, like a REC key. Transport keys sit side by side in a **key bank**, a recessed black slot. Close/dismiss keys stay flat (no aluminium). At least 44 × 44 px.
- **Fader:** a native `<input type=range>` drawn as a dark slot with tick marks and a chrome cap with a grip line. Keyboard and screen readers keep working. A 3-digit VFD readout (`079`) sits next to it.
- **Lamps:** small round lamps; colour is never the only signal (text equivalents for connected/offline/playing/on).
- **Focus:** 2 px `--accent` ring, always visible.

## Dialogs

Panels slide up from the bottom on phones and open centred on desktop, styled as a removable console module: black panel, chrome edge, legend on top. The device picker is a **speaker selector** of latching keys; the pairing sheet shows the QR on a paper label and the link in the display.

## Motion

The desktop window runs in WebKitGTK, which on many Linux machines composites on the CPU: any continuous 60 fps animation there costs a full core (measured 107% on the dev laptop) and makes faders stutter. So motion is **event-driven by default**:

- VU needles swing up when something starts playing and settle at a steady "playing" position; they fall back when everything stops.
- A cassette's reels turn for ~3.5 s when it starts playing or changes track, then rest.
- The dial pointer sweeps only while (re)connecting.
- The **FX** key (radio band, remembered per device) turns on continuous animation: reels keep turning, needles keep dancing. Its tooltip says it uses more CPU.
- Decoration always pauses while a fader is being dragged and while the window is hidden; everything stops under `prefers-reduced-motion`.
- Moving parts are HTML boxes animated with `transform` on their own layers; never animate SVG children, layout properties or large gradients.

## Accessibility

Measured: on the black panels `--ink` ≥ 14:1, `--ink-2` ≥ 7:1, display colours ≥ 10:1, `--accent` ≥ 5.7:1; text printed on the case uses `--body-ink` (≥ 10:1 on `--body` in both finishes). Decoration (grilles, handle, VU meters, reels) is `aria-hidden`. Touch targets ≥ 44 px; no sideways scrolling at 360 px.
