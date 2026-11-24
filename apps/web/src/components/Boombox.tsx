// SPDX-License-Identifier: Apache-2.0
// The boom box itself: handle, case, speakers, VU meters, badge and dial.
// Everything here is decoration (aria-hidden) except what the dial says.

import type { ReactNode } from "react";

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
function Driver({ size, live, tweeter = false }: { size: string; live: boolean; tweeter?: boolean }) {
  return (
    <div className="chrome aspect-square shrink-0 rounded-full p-[5%] shadow-[0_6px_14px_rgba(0,0,0,0.55)]" style={{ width: size }}>
      <div className={`relative h-full w-full overflow-hidden rounded-full bg-[#0b0b0d] shadow-[inset_0_4px_10px_rgba(0,0,0,0.95)] ${live ? "is-live" : ""}`}>
        {tweeter ? (
          <div className="absolute inset-[18%] rounded-full bg-[radial-gradient(circle_at_40%_35%,#6b6b72,#26262b_45%,#121214_75%)] shadow-[0_0_0_3px_#050506]" />
        ) : (
          <div className="woofer absolute inset-[7%] rounded-full bg-[radial-gradient(circle,#2e2e34_0_11%,#060607_12%_14%,#1d1d22_15%_30%,#16161a_31%_33%,#1b1b20_34%_52%,#141417_53%_55%,#19191d_56%_74%,#060607_75%_78%,#26262b_79%_90%,#0e0e10_91%)]">
            <div className="absolute inset-[38%] rounded-full bg-[radial-gradient(circle_at_40%_35%,#55555c,#1c1c20_70%)] shadow-[0_2px_4px_rgba(0,0,0,0.8)]" />
          </div>
        )}
      </div>
    </div>
  );
}

/** One side's speaker: a tweeter over a big woofer, in a grille panel. */
export function Speaker({ live }: { live: boolean }) {
  return (
    <div className="well grille flex flex-col items-center gap-[8%] px-[10%] py-[14%]" aria-hidden="true">
      <Driver size="38%" live={false} tweeter />
      <Driver size="100%" live={live} />
    </div>
  );
}

/** On narrow screens the speakers become grille strips above and below the console. */
export function GrilleStrip({ live }: { live: boolean }) {
  return (
    <div className="well grille relative flex h-14 items-center justify-between overflow-hidden px-3 sm:h-16" aria-hidden="true">
      <Driver size="2.75rem" live={live} />
      <div className="mx-3 h-px flex-1 bg-[linear-gradient(90deg,transparent,rgba(255,255,255,0.08),transparent)]" />
      <Driver size="2.75rem" live={live} />
    </div>
  );
}

/** An analogue VU meter. Decorative: the needle sways while something plays. */
function VuMeter({ label, live, right }: { label: string; live: boolean; right?: boolean }) {
  const ticks = [-48, -36, -24, -12, 0, 12, 24, 36, 48];
  return (
    <svg viewBox="0 0 120 64" className={`h-auto w-full ${live ? "is-live" : ""}`} role="presentation">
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
      <g className={`needle ${right ? "needle-r" : ""}`} style={{ transformOrigin: "60px 60px", transformBox: "view-box" }}>
        <line x1="60" y1="60" x2="60" y2="14" stroke="#d2321a" strokeWidth="1.6" strokeLinecap="round" />
      </g>
      <circle cx="60" cy="60" r="4" fill="#1a1a1a" />
    </svg>
  );
}

export function VuMeters({ live }: { live: boolean }) {
  return (
    <div className="mx-auto grid w-full max-w-[560px] grid-cols-2 gap-3" aria-hidden="true">
      {(["L", "R"] as const).map((l) => (
        <div key={l} className="vfd-glass p-1.5">
          <VuMeter label={l} live={live} right={l === "R"} />
        </div>
      ))}
    </div>
  );
}

/** The chrome name plate plus the model line printed under it. */
export function Badge({ small = false }: { small?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col items-start gap-1.5">
      <span
        className={`chrome inline-block rounded-[4px] border border-black/60 font-legend leading-none font-bold tracking-[0.04em] uppercase italic shadow-[0_2px_3px_rgba(0,0,0,0.5)] ${
          small ? "px-2 py-1 text-[18px]" : "px-2.5 py-1.5 text-[22px]"
        }`}
      >
        Boom Box
      </span>
      <span className="legend hidden text-[10px] text-body-ink opacity-80 sm:block">Stereo radio cassette · BBX-1</span>
    </div>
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
        <div
          className={`absolute -top-1 bottom-[-14px] w-[2px] bg-accent shadow-[0_0_6px_var(--accent)] transition-[left] duration-700 ${
            tuned ? "left-[61%]" : "animate-[sweep_3s_ease-in-out_infinite_alternate]"
          }`}
        />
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
 * Handle, case and speakers around the console. On wide screens the speakers
 * stand left and right; on narrow ones they become grille strips.
 */
export function BoomboxShell({ live, top, children }: { live: boolean; top: ReactNode; children: ReactNode }) {
  return (
    <div className="safe-x mx-auto max-w-[1280px] pt-[calc(0.75rem+env(safe-area-inset-top))] pb-[calc(2rem+env(safe-area-inset-bottom))]">
      <Handle />
      <div className="chassis px-3 pt-4 pb-4 sm:px-5 sm:pt-5 lg:px-6 lg:pb-6">
        {top}
        <div className="mt-4 grid gap-4 lg:mt-5 lg:grid-cols-[minmax(150px,0.8fr)_minmax(0,3fr)_minmax(150px,0.8fr)] lg:gap-6">
          <div className="hidden lg:block">
            <div className="sticky top-6">
              <Speaker live={live} />
            </div>
          </div>
          <div className="flex min-w-0 flex-col gap-5">
            <div className="lg:hidden">
              <GrilleStrip live={live} />
            </div>
            {children}
            <div className="lg:hidden">
              <GrilleStrip live={live} />
            </div>
          </div>
          <div className="hidden lg:block">
            <div className="sticky top-6">
              <Speaker live={live} />
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
