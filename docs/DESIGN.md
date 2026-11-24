# Boom Box — Visual design

Status: adopted 2026-11-25. Applies to every Boom Box UI: the desktop window, the phone remote, and later the native mobile app.

## Direction: hi-fi hardware

Boom Box should look like a well-made piece of audio gear in a hi-fi rack — a routing pre-amp — not like a web template. Think of the front panels of Braun and Technics components, studio mixers and Teenage Engineering devices: matte surfaces, engraved legends, small LED indicators, level meters, rectangular controls. We borrow their discipline, not their textures: everything stays flat. No fake brushed metal, no screws, no wood.

### Things we never do

These are what made the first UI look machine-generated:

- glows, radial background gradients, coloured shadows
- pill shapes and large rounded corners (anything above 4 px, except round LEDs)
- frosted or blurred backdrops (glassmorphism)
- floating cards with drop shadows as the main layout unit
- count badges next to section titles (`PLAYING (2)`)
- two-tone wordmarks, gradient text, gradient buttons
- bouncy or springy motion

## Colour

Two panel finishes: **graphite** (dark, default) and **enamel** (light, follows `prefers-color-scheme`). One accent: **amber**, the colour of an indicator lamp. Green and red appear only as small LEDs, never as large fills.

| Token | Graphite (dark) | Enamel (light) | Used for |
| --- | --- | --- | --- |
| `--panel` | `#16171a` | `#ece8df` | page / faceplate |
| `--well` | `#0e0f11` | `#e0dbcd` | recessed areas: meter tracks, inputs, toasts |
| `--raised` | `#1d1f23` | `#f6f3ec` | hovered or selected row, sheets |
| `--rule` | `#2a2c31` | `#cfc8b8` | hairline engraving between rows and sections |
| `--rule-strong` | `#666a72` | `#857c68` | control borders, sheet border (≥ 3:1 non-text contrast) |
| `--ink` | `#ebe7dc` | `#1c1b18` | primary text, legends on buttons |
| `--ink-2` | `#a19d92` | `#55514a` | secondary text, section legends (≥ 4.5:1 on panel) |
| `--ink-3` | `#6f6c64` | `#8a8478` | decorative only (unlit LED, meter off-segments), never for text |
| `--amber` | `#f2a33a` | `#a05500` | accent: lit LED, meter fill, selection, focus, primary button |
| `--amber-ink` | `#1a1206` | `#fffaf0` | text on amber |
| `--led-green` | `#6fd36a` | `#2c8a37` | connected / online |
| `--led-red` | `#ef5a50` | `#b8372f` | offline / error |
| `--meter-on` | `#d79237` | `#c47a1c` | lit meter segments: a calmer lamp than `--amber`, so a page of meters isn't loud |
| `--meter-off` | `#2c2e33` | `#d3ccbb` | unlit meter segments (decorative) |

## Type

- **Body:** system UI sans (`system-ui`), 15 px; secondary lines 13 px. Plain sentence case for all real copy.
- **Legends:** Barlow Condensed 600, uppercase, 12 px, `letter-spacing: 0.08em`, colour `--ink-2`. Used for section titles, control labels and button text, like the printed legends on a faceplate. Not for sentences.
- **Readouts:** JetBrains Mono 400/500 with tabular figures, for every number and technical value: volume `079`, latency `145 ms`, adapter `hci0`, server name, pairing countdown.
- **Wordmark:** `BOOM BOX` in Barlow Condensed 700, single colour `--ink`, preceded by a small round power LED (amber when connected, `--ink-3` when not).

Fonts are bundled with the app (`@fontsource`, SIL Open Font License), never loaded from a CDN: the phone loads the UI from the user's own computer, often without internet.

## Shape and depth

- Corner radius: **2 px** for controls and tags, **4 px** for sheets. Round only for LEDs.
- Structure comes from **hairline rules** (`1px solid var(--rule)`), not boxes: sections are separated by a rule with the legend sitting on it, rows by a rule.
- No drop shadows, except a single crisp one under an open sheet/dialog (`0 24px 48px rgba(0,0,0,.45)`).
- Pressed controls sink: background goes one step darker and content moves down 1 px. That's the only "depth".
- Modal backdrop: flat `rgba(0,0,0,.6)`, no blur.

## Components

**Top bar.** Power LED + wordmark on the left; server name in mono and a status legend (`ONLINE` / `CONNECTING` / `LINK LOST`) next to it; `PAIR PHONE` button on the right. A rule underneath.

**Section header.** Legend on the left of a full-width hairline: `SOURCES ────────────`. No counts.

**Source row (an app).** A row, not a card.
1. Artwork 44 px square (2 px radius) or a monogram tile (`--well`, mono letters). Playback LED next to the app name: amber when playing, unlit when paused/no media.
2. App name (15 px semibold) and the track line (13 px, `--ink-2`).
3. Transport: three square 36 px buttons (previous, play/pause, next) with `--rule-strong` borders; play/pause filled `--ink` with `--panel` icon. Hidden when the app has no media session.
4. Volume: a segmented level meter (see below) with the value as a 3-digit mono readout.
5. Routing line: legend `OUT`, then one tag per device it plays on, then a `ROUTE` button that opens the device picker. Tags are rectangles with an LED dot (green connected, red offline) and the device's short name.

**Output row (a device).** Status LED, device name, a mono readout line (`BT · HCI0 · 145 MS`, `WIRED · 21 MS · DEFAULT`, `WI-FI · ~2 S`; the adapter only appears on machines with more than one Bluetooth radio), a quiet `FALLBACK` latching button top right (no border, its own LED lights amber when on), the volume meter, and a `FROM` line listing the apps playing there in 13 px text. Offline devices: LED red, readout starts with `OFFLINE`, volume disabled.

**Level meter (volume).** A native `<input type=range>` (keyboard and screen readers keep working) styled as a recessed 8 px `--well` track of fixed 6 px segments with 3 px gaps, so every meter looks the same at any width. Segments up to the value use `--meter-on`, the rest `--meter-off`. The thumb is a rectangular fader cap (12 × 24 px, `--ink`, 1 px radius) with a centre line, sitting on the edge of the lit part. A 3-digit mono readout (`079`) follows. Hit area stays 44 px tall.

**Buttons.** Rectangular, 2 px radius, 1 px `--rule-strong` border, legend type. Primary: amber fill, `--amber-ink` text. Icon buttons are square. Minimum target 44 × 44 px on touch screens (the visible box may be smaller inside a larger hit area).

**Device picker (sheet).** Bottom sheet on phones, centred dialog on desktop, `--raised` background, 4 px radius, `--rule-strong` border. Header legend `ROUTE · SPOTIFY` and a square close button. Each device is a channel row: a square LED key (hollow when off, amber when selected), kind icon, name, mono meta. `ALL DEVICES` row at the top. Warnings render as an amber-edged strip with an amber LED and plain sentence text. Primary button `PLAY HERE` / `PLAY ON 2 DEVICES`.

**Toasts.** A status strip like a small LCD: `--well` background, mono 13 px text, LED coloured by level, square corners, bottom of the screen.

**Saved routes.** Section `SAVED ROUTES`: rows reading `Spotify → Speakers + Boult` with a `CLEAR` legend button.

**Empty states and screens.** Mono, uppercase legend plus one plain sentence, e.g. `NO SOURCES` / "Play something on this computer and it shows up here."

## Motion

Only state changes animate: LEDs fade in 120 ms, meters follow the value without easing flourishes, sheets slide 160 ms ease-out. Respect `prefers-reduced-motion` (no slides, instant changes).

## Accessibility

All text meets WCAG AA contrast (4.5:1, large text 3:1) in both finishes; `--ink-3` is never used for text. Measured: `--ink` ≥ 14:1, `--ink-2` ≥ 5.7:1 on every surface, text on amber ≥ 5.3:1, control borders and amber ≥ 3:1 against the panel. Focus is always visible: 2 px amber outline, 2 px offset. LED meaning is never colour-only: every LED has a text equivalent (`CONNECTED`, `OFFLINE`, the play/pause button state).
