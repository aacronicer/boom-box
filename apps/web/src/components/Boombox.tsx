// SPDX-License-Identifier: Apache-2.0
// The boom box itself: handle, case, speakers, VU meters, badge and dial.
// Everything here is decoration (aria-hidden) except what the dial says.

import { type ReactNode, useEffect, useRef } from "react";

import { decorPaused } from "../lib/decor";
import { AUTHOR, STAGE, versionLabel } from "../lib/release";
import { needleAngle, subscribeLevels } from "../lib/levels";

/** Chrome carry handle with two mounts, sitting on top of the case. */
export function Handle() {
  return (
    <div className="relative mx-auto h-9 w-[46%] max-w-[440px] min-w-[180px]" aria-hidden="true">
      <div className="chrome absolute inset-x-0 top-0 h-[18px] rounded-full shadow-[0_3px_6px_rgba(0,0,0,0.5)]">
        {/* rubber grip */}
        <div className="absolute inset-y-[4px] right-[18%] left-[18%] rounded-full bg-[repeating-linear-gradient(90deg,#151517_0_3px,#26262a_3px_5px)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.8)]" />
      </div>
      <div className="absolute top-[10px] left-[4%] h-[26px] w-[34px] rounded-t-[6px] bg-body shadow-[inset_0_1px_0_rgba(255,255,255,0.14)]" />
      <div className="absolute top-[10px] right-[4%] h-[26px] w-[34px] rounded-t-[6px] bg-body shadow-[inset_0_1px_0_rgba(255,255,255,0.14)]" />
    </div>
  );
}

/**
 * A round driver: chrome ring, rubber surround, ribbed cone and dust cap
 * (a woofer), or a small dome (a tweeter).
 */
function Driver({ size, tweeter = false }: { size: string; tweeter?: boolean }) {
  return (
    // The rim is 5% of the driver's own width (a bare `p-[5%]` would be 5% of the parent's).
    <div
      className="chrome aspect-square shrink-0 rounded-full shadow-[0_6px_14px_rgba(0,0,0,0.55)]"
      style={{ width: size, padding: `calc(${size} * 0.05)` }}
    >
      <div className="relative h-full w-full overflow-hidden rounded-full bg-[#0b0b0d] shadow-[inset_0_4px_10px_rgba(0,0,0,0.95)]">
        {tweeter ? (
          <div className="absolute inset-[18%] rounded-full bg-[radial-gradient(circle_at_40%_35%,#6b6b72,#26262b_45%,#121214_75%)] shadow-[0_0_0_3px_#050506]" />
        ) : (
          <div className="absolute inset-[7%] rounded-full bg-[radial-gradient(circle,#2e2e34_0_11%,#060607_12%_14%,#1d1d22_15%_30%,#16161a_31%_33%,#1b1b20_34%_52%,#141417_53%_55%,#19191d_56%_74%,#060607_75%_78%,#26262b_79%_90%,#0e0e10_91%)]">
            <div className="absolute inset-[38%] rounded-full bg-[radial-gradient(circle_at_40%_35%,#55555c,#1c1c20_70%)] shadow-[0_2px_4px_rgba(0,0,0,0.8)]" />
          </div>
        )}
      </div>
    </div>
  );
}

/**
 * One side's speaker cabinet, as tall as the console: a tweeter over a big
 * woofer at the top, a second woofer at the bottom, grille all the way down.
 */
export function Speaker() {
  return (
    <div className="well grille flex h-full flex-col items-center justify-between gap-8 px-[10%] py-[14%] lg:py-10" aria-hidden="true">
      <div className="flex w-full flex-col items-center gap-6">
        <Driver size="40%" tweeter />
        <Driver size="100%" />
      </div>
      <Driver size="78%" />
    </div>
  );
}

/** On narrow screens a plain grille strip closes off the bottom of the case. */
export function GrilleStrip() {
  return <div className="well grille h-10" aria-hidden="true" />;
}

/** An analogue VU meter face. Decorative: the needle is drawn on top by `Meter`. */
function VuMeter({ label }: { label: string }) {
  const ticks = [-48, -36, -24, -12, 0, 12, 24, 36, 48];
  return (
    <svg viewBox="0 0 120 64" className="block h-auto w-full" role="presentation">
      <defs>
        <linearGradient id={`vu-face-${label}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fbecc4" />
          <stop offset="1" stopColor="#e9d29a" />
        </linearGradient>
      </defs>
      <rect x="1" y="1" width="118" height="62" rx="5" fill={`url(#vu-face-${label})`} stroke="#000" strokeOpacity=".6" />
      {ticks.map((a) => {
        const rad = ((a - 90) * Math.PI) / 180;
        const red = a >= 24;
        const r1 = 44;
        const r2 = a % 24 === 0 ? 36 : 39;
        return (
          <line
            key={a}
            x1={60 + r1 * Math.cos(rad)}
            y1={60 + r1 * Math.sin(rad)}
            x2={60 + r2 * Math.cos(rad)}
            y2={60 + r2 * Math.sin(rad)}
            stroke={red ? "#c8321b" : "#3a2f1c"}
            strokeWidth={a % 24 === 0 ? 1.6 : 1}
          />
        );
      })}
      <path d="M 77.7 19.4 A 44 44 0 0 1 93 30.6" fill="none" stroke="#c8321b" strokeWidth="2.4" />
      <text x="60" y="44" textAnchor="middle" fontSize="11" fontWeight="700" fill="#3a2f1c" fontFamily="Barlow Condensed, sans-serif" letterSpacing="1">
        VU
      </text>
      <text x="8" y="58" fontSize="7" fill="#3a2f1c" fontFamily="Barlow Condensed, sans-serif">
        {label}
      </text>
    </svg>
  );
}

const reducedMotion = () =>
  typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * One VU meter. The needle follows the real output level of its side; it is
 * moved directly (no React render) and stands still while decoration is paused.
 */
function Meter({ side }: { side: "left" | "right" }) {
  const needle = useRef<HTMLDivElement>(null);
  useEffect(
    () =>
      subscribeLevels((levels) => {
        const el = needle.current;
        if (!el || decorPaused() || reducedMotion()) return;
        el.style.transform = `rotate(${needleAngle(levels[side]).toFixed(1)}deg)`;
      }),
    [side],
  );
  return (
    <div className="vfd-glass min-w-0 flex-1 p-1.5">
      <div className="relative">
        <VuMeter label={side === "left" ? "L" : "R"} />
        {/* The needle is an HTML box so it moves on the compositor. Pivot at (60, 60) of 120 × 64. */}
        <div ref={needle} className="needle absolute bottom-[6.25%] left-[calc(50%-1px)] h-[72%] w-[2px] rounded-full bg-[#d2321a]" />
        <div className="absolute bottom-[6.25%] left-1/2 size-[6.5%] -translate-x-1/2 translate-y-1/2 rounded-full bg-[#1a1a1a]" style={{ aspectRatio: "1" }} />
      </div>
    </div>
  );
}

/**
 * The meter bridge: two VU meters with a stereo lamp between them. On narrow
 * screens the speakers can't stand beside the console, so a woofer flanks
 * each meter instead, all on one grille.
 */
export function VuMeters({ live }: { live: boolean }) {
  return (
    <div className="well grille flex items-center gap-2 p-2 sm:gap-3 sm:p-3 lg:mx-auto lg:w-full lg:max-w-[620px] lg:bg-none" aria-hidden="true">
      <div className="lg:hidden">
        <Driver size="clamp(3.25rem, 15vw, 5.5rem)" />
      </div>
      <Meter side="left" />
      <div className="hidden w-14 shrink-0 flex-col items-center gap-2 lg:flex">
        <span className={`lamp ${live ? "lamp-rec" : ""}`} />
        <span className="legend text-[10px] text-ink-2">Stereo</span>
      </div>
      <Meter side="right" />
      <div className="lg:hidden">
        <Driver size="clamp(3.25rem, 15vw, 5.5rem)" />
      </div>
    </div>
  );
}

/** The chrome name plate plus the model line printed under it. */
export function Badge({ small = false }: { small?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col items-start gap-1.5">
      <div className="flex items-center gap-2">
        <span
          className={`chrome inline-block rounded-[4px] border border-black/60 font-legend leading-none font-bold tracking-[0.04em] uppercase italic shadow-[0_2px_3px_rgba(0,0,0,0.5)] ${
            small ? "px-2 py-1 text-[18px]" : "px-2.5 py-1.5 text-[22px]"
          }`}
        >
          Boom Box
        </span>
        <BetaSticker />
      </div>
      <span className="legend hidden text-[10px] text-body-ink opacity-80 sm:block">Stereo radio cassette · BBX-1</span>
    </div>
  );
}

/** A sticker on the case: this is a beta, and which version. */
function BetaSticker() {
  const version = versionLabel();
  return (
    <span
      className="inline-flex -rotate-3 flex-col items-center rounded-[3px] bg-accent px-1.5 py-0.5 leading-none text-black shadow-[0_1px_2px_rgba(0,0,0,0.5)]"
      title={`${STAGE} ${version}: things may change or break`}
    >
      <span className="font-legend text-[11px] font-bold tracking-[0.14em] uppercase">{STAGE}</span>
      <span className="font-mono text-[9px]">{version}</span>
    </span>
  );
}

/** The maker's plate at the foot of the case: who built Boom Box, and with what. */
export function MakerPlate() {
  return (
    <div className="mx-auto flex w-fit flex-wrap items-center justify-center gap-x-1 text-body-ink">
      <MakerLink />
      <span className="legend min-h-11 content-center text-[11px] opacity-85">· With Claude</span>
    </div>
  );
}

function MakerLink() {
  return (
    <a
      href={AUTHOR.url}
      target="_blank"
      rel="noopener noreferrer"
      className="flex min-h-11 items-center gap-2 rounded-[4px] pr-1 pl-3 opacity-85 hover:opacity-100"
      title={`${AUTHOR.url} (opens in your browser)`}
    >
      <span className="legend text-[11px]">Built by</span>
      <span className="font-mono text-[12px] underline decoration-1 underline-offset-2">@{AUTHOR.handle}</span>
      <span aria-hidden="true" className="text-[12px]">
        ↗
      </span>
      <span className="sr-only">(GitHub, opens in a new window)</span>
    </a>
  );
}

/**
 * The tuning dial window: an FM scale with a pointer, and a display line.
 * `tuned` parks the pointer; otherwise it sweeps (searching).
 */
export function Dial({ tuned, children }: { tuned: boolean; children: ReactNode }) {
  const marks = [88, 92, 96, 100, 104, 108];
  return (
    <div className="vfd-glass relative min-w-0 overflow-hidden px-3 pt-1.5 pb-2">
      <div className="relative h-5" aria-hidden="true">
        <div className="vfd flex justify-between text-[9px] opacity-70">
          {marks.map((m) => (
            <span key={m}>{m}</span>
          ))}
        </div>
        <div className="dial-ticks absolute inset-x-0 bottom-0 h-1.5" />
        <div className={`dial-pointer ${tuned ? "" : "is-searching"}`}>
          <div className="h-full w-[2px] bg-accent shadow-[0_0_6px_var(--accent)]" />
        </div>
      </div>
      <div className="relative mt-1.5 flex min-w-0 items-center gap-2">{children}</div>
    </div>
  );
}

/** A labelled console panel: legend printed on the case, controls in a recessed well. */
export function Panel({
  id,
  title,
  note,
  hint,
  children,
}: {
  id: string;
  title: string;
  note?: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="min-w-0">
      <div className="mb-2 flex min-w-0 items-baseline gap-2.5 px-1">
        <h2 id={id} className="legend shrink-0 text-body-ink">
          {title}
        </h2>
        {note && <span className="truncate text-[12px] text-body-ink opacity-80">{note}</span>}
        {hint && <span className="ml-auto hidden shrink-0 text-[12px] text-body-ink opacity-80 md:block">{hint}</span>}
      </div>
      <div className="well min-w-0 px-3 sm:px-4">{children}</div>
    </section>
  );
}

/**
 * Handle, case and speakers around the console. On wide screens the speaker
 * cabinets stand left and right, as tall as the console; on narrow ones the
 * woofers move into the meter bridge and a grille strip closes the bottom.
 */
export function BoomboxShell({ top, children }: { top: ReactNode; children: ReactNode }) {
  return (
    <div className="safe-x mx-auto max-w-[1280px] 2xl:max-w-[1760px] pt-[calc(0.75rem+env(safe-area-inset-top))] pb-[calc(2rem+env(safe-area-inset-bottom))]">
      <Handle />
      <div className="chassis px-3 pt-4 pb-4 sm:px-5 sm:pt-5 lg:px-6 lg:pb-6">
        {top}
        <div className="mt-4 grid gap-4 lg:mt-5 lg:grid-cols-[minmax(150px,0.8fr)_minmax(0,3fr)_minmax(150px,0.8fr)] lg:gap-6 2xl:grid-cols-[minmax(0,250px)_minmax(0,1fr)_minmax(0,250px)]">
          <div className="hidden lg:block">
            <Speaker />
          </div>
          <div className="flex min-w-0 flex-col gap-5">
            {children}
            <div className="lg:hidden">
              <GrilleStrip />
            </div>
          </div>
          <div className="hidden lg:block">
            <Speaker />
          </div>
        </div>
        <div className="mt-3 lg:mt-4">
          <MakerPlate />
        </div>
      </div>
    </div>
  );
}
