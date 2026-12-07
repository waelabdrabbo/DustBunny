import { useId } from "react";
import { cn } from "@/lib/format";

export type BrandIllustrationKind =
  | "drop"
  | "sweep"
  | "clean"
  | "history"
  | "duplicates"
  | "search-empty"
  | "dev-runtimes"
  | "rules"
  | "compare"
  | "no-changes"
  | "error"
  | "desktop-only"
  | "cloud-missing";

const BUNNY_BODY_PATH =
  "M743.04,613.42c-12.36-44.36-35.39-84.25-66.17-116.77-38.6-40.78-89.31-69.9-146.4-81.63-18.23-3.76-37.13-5.72-56.5-5.72s-38.27,1.96-56.54,5.72c-57.09,11.74-107.8,40.85-146.4,81.63-30.78,32.51-53.81,72.41-66.17,116.77-51.37,24.32-86.95,76.61-86.95,137.21,0,83.77,67.94,151.71,151.71,151.71,7.64,0,15.13-.55,22.47-1.66,48.86,41.96,112.37,67.31,181.87,67.31s132.97-25.35,181.83-67.31c7.34,1.11,14.87,1.66,22.51,1.66,83.77,0,151.68-67.94,151.68-151.71,0-60.6-35.54-112.93-86.95-137.21Z";

const BUNNY_EAR_PATH =
  "M422.5,515 C365,548 300,535 271.03,496.65 C226.56,467.9 182.16,418.23 147.4,341.24 C85.92,204.99 97.84,91.06 161.28,62.43 C224.72,33.79 307.83,102.14 369.31,238.39 C396.51,298.69 418.2,374 426.5,455 C428.8,478 426.5,500 422.5,515 Z";

const BUNNY_FLOP_BASE_PATH =
  "M662.38,181.54 C658.61,181.54 654.84,181.62 651.08,181.87 C639.99,182.62 628.82,184.56 618.47,188.75 C613.02,190.93 607.99,194.08 603.53,197.88 C599.61,201.22 596.31,204.99 593.42,209.04 C586.48,218.8 581.95,230.24 577.14,241.29 C573.35,250 569.77,258.8 566.32,267.65 C559.76,284.48 553.94,301.6 548.9,318.94 C544.13,335.36 540.06,352 536.85,368.8 C535.34,376.69 534.02,384.61 532.93,392.57 C532.67,394.43 529.84,414.89 530.47,415.02 C529,458 599,518 676.87,496.65 C704.72,478.68 732.56,452.4 758.01,416.38 C779,338 739,224 662.38,181.54 Z";

const BUNNY_FLOP_TIP_PATH =
  "M833.71,246.22c-.27-.21-.57-.41-.84-.62-6.7-5.09-13.74-10.02-21.12-14.77-31.85-20.51-65.24-34.84-96.33-42.58-.69-.16-1.38-.34-2.07-.49-.84-.2-1.67-.39-2.5-.58-3.43-.74-6.88-1.43-10.33-2.04-3.47-.61-6.94-1.16-10.43-1.64-2.76-.37-5.53-.68-8.3-.95-1.14-.11-2.28-.21-3.41-.3-1.56-.13-3.13-.23-4.7-.33-1.39-.08-2.78-.18-4.17-.23-2.39-.07-4.8-.18-7.13-.15-28.98.42-52.63,8.75-66.14,25.56-1.03,1.29-2.03,2.62-2.92,3.99-.04.07-.07.11-.11.18-2.18,3.36-3.95,6.9-5.28,10.63-.04,0-.04.04-.04.04-15.72,43.81,25.87,111.56,102,160.53,22.39,14.44,45.56,25.76,68.13,33.91.56.2,1.13.43,1.7.63,62.89,22.36,121.08,19.78,145.66-10.81,30.63-38.12-1.33-106.58-71.67-159.98Z";

type EarPose = "signature" | "alert";
type EyeMood =
  "default" | "up" | "up-right" | "happy" | "right" | "left" | "curious";
type BunnyTint = "white" | "blue";

function BunnyDefs({
  id,
  tint = "white",
}: {
  id: (name: string) => string;
  tint?: BunnyTint;
}) {
  const palette =
    tint === "blue"
      ? {
          b0: "#f1f7ff",
          b1: "#dcebff",
          b2: "#bfd9fb",
          b3: "#a7cbf8",
          e0: "#eff6ff",
          e1: "#d5e7fe",
          e2: "#b6d4fb",
          fb0: "#f1f7ff",
          fb1: "#dcebff",
          fb2: "#accbf7",
          ft0: "#f1f7ff",
          ft1: "#e3f0ff",
          ft2: "#c4ddfc",
        }
      : {
          b0: "#ffffff",
          b1: "#f6f9fe",
          b2: "#e4edf9",
          b3: "#d4e1f3",
          e0: "#ffffff",
          e1: "#f1f6fd",
          e2: "#cedcf0",
          fb0: "#ffffff",
          fb1: "#f1f5fb",
          fb2: "#cad6e6",
          ft0: "#ffffff",
          ft1: "#f5f8fc",
          ft2: "#e2eaf4",
        };

  return (
    <>
      <radialGradient id={id("ground")} cx="50%" cy="50%" r="50%">
        <stop offset="0%" stopColor="#0b2149" stopOpacity="0.09" />
        <stop offset="100%" stopColor="#0b2149" stopOpacity="0" />
      </radialGradient>
      <radialGradient
        id={id("body")}
        cx="40%"
        cy="24%"
        r="76%"
        fx="38%"
        fy="20%"
      >
        <stop offset="0%" stopColor={palette.b0} />
        <stop offset="56%" stopColor={palette.b1} />
        <stop offset="86%" stopColor={palette.b2} />
        <stop offset="100%" stopColor={palette.b3} />
      </radialGradient>
      <linearGradient id={id("ear-l")} x1="18%" y1="4%" x2="88%" y2="96%">
        <stop offset="0%" stopColor={palette.e0} />
        <stop offset="58%" stopColor={palette.e1} />
        <stop offset="100%" stopColor={palette.e2} />
      </linearGradient>
      <linearGradient
        id={id("flop-base")}
        gradientUnits="userSpaceOnUse"
        x1="575"
        y1="281"
        x2="753"
        y2="432"
      >
        <stop offset="0%" stopColor={palette.fb0} />
        <stop offset="28%" stopColor={palette.fb0} />
        <stop offset="64%" stopColor={palette.fb1} />
        <stop offset="100%" stopColor={palette.fb2} />
      </linearGradient>
      <linearGradient
        id={id("flop-tip")}
        gradientUnits="userSpaceOnUse"
        x1="601"
        y1="252"
        x2="915"
        y2="382"
      >
        <stop offset="0%" stopColor={palette.ft0} />
        <stop offset="24%" stopColor={palette.ft0} />
        <stop offset="62%" stopColor={palette.ft1} />
        <stop offset="100%" stopColor={palette.ft2} />
      </linearGradient>
      <filter
        id={id("bunny-shadow")}
        x="-24%"
        y="-24%"
        width="148%"
        height="152%"
      >
        <feDropShadow
          dx="0"
          dy="4"
          stdDeviation="7.5"
          floodColor="#0b2149"
          floodOpacity="0.09"
        />
      </filter>
      <filter
        id={id("prop-shadow")}
        x="-30%"
        y="-30%"
        width="160%"
        height="172%"
      >
        <feDropShadow
          dx="0"
          dy="3.5"
          stdDeviation="5.5"
          floodColor="#0b2149"
          floodOpacity="0.12"
        />
      </filter>
    </>
  );
}

function BunnyEyes({ mood }: { mood: EyeMood }) {
  if (mood === "happy") {
    return (
      <g stroke="#172338" strokeWidth="30" strokeLinecap="round" fill="none">
        <path d="M366 646 C384 606 436 606 454 646" />
        <path d="M554 640 C572 600 624 600 642 640" />
      </g>
    );
  }

  if (mood === "up") {
    return (
      <>
        <g transform="rotate(-8 422 602)">
          <ellipse cx="422" cy="602" rx="37" ry="57" fill="#172338" />
          <circle cx="418" cy="574" r="18" fill="#ffffff" />
        </g>
        <g transform="rotate(-8 610 596)">
          <ellipse cx="610" cy="596" rx="37" ry="57" fill="#172338" />
          <circle cx="606" cy="568" r="18" fill="#ffffff" />
        </g>
      </>
    );
  }

  if (mood === "left") {
    return (
      <>
        <g transform="rotate(-7 346 636)">
          <ellipse cx="346" cy="636" rx="37" ry="56" fill="#172338" />
          <circle cx="332" cy="612" r="18" fill="#ffffff" />
        </g>
        <g transform="rotate(-7 532 642)">
          <ellipse cx="532" cy="642" rx="37" ry="56" fill="#172338" />
          <circle cx="518" cy="618" r="18" fill="#ffffff" />
        </g>
      </>
    );
  }

  if (mood === "curious") {
    return (
      <>
        <g transform="rotate(-6 392 628)">
          <ellipse cx="392" cy="628" rx="36" ry="54" fill="#172338" />
          <circle cx="383" cy="604" r="17.5" fill="#ffffff" />
        </g>
        <g transform="rotate(-4 576 622)">
          <ellipse cx="576" cy="622" rx="43" ry="63" fill="#172338" />
          <circle cx="564" cy="593" r="21" fill="#ffffff" />
          <circle cx="590" cy="644" r="7.5" fill="#ffffff" opacity="0.58" />
        </g>
      </>
    );
  }

  const dx = mood === "right" ? 16 : mood === "up-right" ? 22 : 0;
  const dy = mood === "up-right" ? -20 : 0;
  const catchDx = mood === "up-right" ? -4 : -8;
  const catchDy = -24;
  return (
    <>
      <g transform={`rotate(-8 ${426 + dx} ${642 + dy})`}>
        <ellipse cx={426 + dx} cy={642 + dy} rx="37" ry="57" fill="#172338" />
        <circle
          cx={426 + dx + catchDx}
          cy={642 + dy + catchDy}
          r="18"
          fill="#ffffff"
        />
      </g>
      <g transform={`rotate(-8 ${614 + dx} ${636 + dy})`}>
        <ellipse cx={614 + dx} cy={636 + dy} rx="37" ry="57" fill="#172338" />
        <circle
          cx={614 + dx + catchDx}
          cy={636 + dy + catchDy}
          r="18"
          fill="#ffffff"
        />
      </g>
    </>
  );
}

function BunnyMascot({
  id,
  x,
  y,
  scale,
  rotate = 0,
  ears = "signature",
  eyes = "default",
  blush = false,
  shadow = true,
}: {
  id: (name: string) => string;
  x: number;
  y: number;
  scale: number;
  rotate?: number;
  ears?: EarPose;
  eyes?: EyeMood;
  blush?: boolean;
  shadow?: boolean;
}) {
  return (
    <g filter={shadow ? `url(#${id("bunny-shadow")})` : undefined}>
      <g
        transform={`translate(${x} ${y}) rotate(${rotate}) scale(${scale}) translate(-474 -688)`}
      >
        {ears === "alert" ? (
          <>
            <g transform="rotate(8 355 485)">
              <path d={BUNNY_EAR_PATH} fill={`url(#${id("ear-l")})`} />
            </g>
            <g transform="rotate(-5 590 455)">
              <path
                d={BUNNY_FLOP_BASE_PATH}
                fill={`url(#${id("flop-base")})`}
              />
              <path d={BUNNY_FLOP_TIP_PATH} fill={`url(#${id("flop-tip")})`} />
            </g>
          </>
        ) : (
          <>
            <path d={BUNNY_EAR_PATH} fill={`url(#${id("ear-l")})`} />
            <path d={BUNNY_FLOP_BASE_PATH} fill={`url(#${id("flop-base")})`} />
            <path d={BUNNY_FLOP_TIP_PATH} fill={`url(#${id("flop-tip")})`} />
          </>
        )}

        <path d={BUNNY_BODY_PATH} fill={`url(#${id("body")})`} />
        {blush ? (
          <>
            <ellipse
              cx="326"
              cy="690"
              rx="42"
              ry="24"
              fill="#61b3ff"
              opacity="0.2"
            />
            <ellipse
              cx="680"
              cy="684"
              rx="42"
              ry="24"
              fill="#61b3ff"
              opacity="0.2"
            />
          </>
        ) : null}
        <BunnyEyes mood={eyes} />
      </g>
    </g>
  );
}

interface Props {
  kind: BrandIllustrationKind;
  animated?: boolean;
  className?: string;
}

export default function BrandIllustration({
  kind,
  animated = false,
  className,
}: Props) {
  const uid = useId().replace(/:/g, "");
  const id = (name: string) => `${uid}-${name}`;

  if (kind === "sweep") {
    return (
      <svg
        className={cn(
          "brand-illustration is-sweep",
          animated && "is-animated",
          className,
        )}
        viewBox="0 0 220 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("sweep-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.13" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id={id("tile-surface")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#f4f8ff" />
            <stop offset="100%" stopColor="#dfecff" />
          </linearGradient>
          <linearGradient
            id={id("tile-folder")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#4da3ff" />
            <stop offset="100%" stopColor="#007aff" />
          </linearGradient>
        </defs>

        <circle
          className="brand-sweep-halo"
          cx="108"
          cy="82"
          r="68"
          fill={`url(#${id("sweep-halo")})`}
        />

        <ellipse
          cx="104"
          cy="135"
          rx="34"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <g
          className="brand-sweep-tile is-a"
          filter={`url(#${id("prop-shadow")})`}
        >
          <g transform="rotate(-7 36 80)">
            <rect
              x="18"
              y="63"
              width="36"
              height="34"
              rx="10"
              fill={`url(#${id("tile-surface")})`}
              stroke="#ffffff"
              strokeOpacity="0.85"
              strokeWidth="1.4"
            />
            <path
              d="M26.5 73.5 H32.2 L34.2 75.7 H45.5 A2 2 0 0 1 47.5 77.7 V86 A2.5 2.5 0 0 1 45 88.5 H27 A2.5 2.5 0 0 1 24.5 86 V75.5 A2 2 0 0 1 26.5 73.5 Z"
              fill={`url(#${id("tile-folder")})`}
            />
            <rect
              x="24.5"
              y="78"
              width="23"
              height="10.5"
              rx="2.4"
              fill="#72bcff"
              fillOpacity="0.45"
            />
          </g>
        </g>

        <g
          className="brand-sweep-tile is-b"
          filter={`url(#${id("prop-shadow")})`}
        >
          <g transform="rotate(7 180 46)">
            <rect
              x="164"
              y="29"
              width="32"
              height="34"
              rx="10"
              fill={`url(#${id("tile-surface")})`}
              stroke="#ffffff"
              strokeOpacity="0.85"
              strokeWidth="1.4"
            />
            <rect
              x="171.5"
              y="39"
              width="12"
              height="3.2"
              rx="1.6"
              fill="#007aff"
            />
            <rect
              x="171.5"
              y="45.2"
              width="17"
              height="2.8"
              rx="1.4"
              fill="#7cb6ff"
            />
            <rect
              x="171.5"
              y="50.8"
              width="13.5"
              height="2.8"
              rx="1.4"
              fill="#a8cdff"
            />
          </g>
        </g>

        <g
          className="brand-sweep-tile is-c"
          filter={`url(#${id("prop-shadow")})`}
        >
          <g transform="rotate(-5 178 104)">
            <rect
              x="161"
              y="88"
              width="34"
              height="32"
              rx="10"
              fill={`url(#${id("tile-surface")})`}
              stroke="#ffffff"
              strokeOpacity="0.85"
              strokeWidth="1.4"
            />
            <rect x="170" y="96" width="7" height="7" rx="2.2" fill="#007aff" />
            <rect x="179" y="96" width="7" height="7" rx="2.2" fill="#5ac8fa" />
            <rect
              x="170"
              y="105"
              width="7"
              height="7"
              rx="2.2"
              fill="#5ac8fa"
            />
            <rect
              x="179"
              y="105"
              width="7"
              height="7"
              rx="2.2"
              fill="#9cc6ff"
            />
          </g>
        </g>

        <BunnyMascot
          id={id}
          x={104}
          y={97}
          scale={0.11}
          ears="signature"
          eyes="default"
        />

        <circle
          className="brand-sweep-dot is-a"
          cx="44"
          cy="40"
          r="2.4"
          fill="#5ac8fa"
          opacity="0.58"
        />
        <circle
          className="brand-sweep-dot is-b"
          cx="144"
          cy="24"
          r="2"
          fill="#007aff"
          opacity="0.45"
        />
        <circle
          className="brand-sweep-dot is-c"
          cx="48"
          cy="118"
          r="2.1"
          fill="#7eb6ff"
          opacity="0.5"
        />
      </svg>
    );
  }

  if (kind === "drop") {
    return (
      <svg
        className={cn("brand-illustration is-drop", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("halo")} cx="50%" cy="46%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.12" />
            <stop offset="68%" stopColor="#007aff" stopOpacity="0.03" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id={id("drop-tile")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#f4f8ff" />
            <stop offset="100%" stopColor="#dfecff" />
          </linearGradient>
          <linearGradient
            id={id("drop-folder")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#4da3ff" />
            <stop offset="100%" stopColor="#007aff" />
          </linearGradient>
        </defs>

        <circle cx="92" cy="77" r="68" fill={`url(#${id("halo")})`} />
        <circle
          cx="92"
          cy="77"
          r="65"
          fill="none"
          stroke="var(--accent)"
          strokeOpacity="0.26"
          strokeWidth="1.5"
          strokeDasharray="5 5"
          strokeLinecap="round"
        />

        <ellipse
          cx="92"
          cy="137"
          rx="32"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={90}
          y={106}
          scale={0.104}
          ears="signature"
          eyes="up"
        />

        <g className="brand-drop-folder" filter={`url(#${id("prop-shadow")})`}>
          <g transform="translate(94 30) rotate(-4) scale(1.04) translate(-36 -80)">
            <rect
              x="18"
              y="63"
              width="36"
              height="34"
              rx="10"
              fill={`url(#${id("drop-tile")})`}
              stroke="#ffffff"
              strokeOpacity="0.85"
              strokeWidth="1.4"
            />
            <path
              d="M26.5 73.5 H32.2 L34.2 75.7 H45.5 A2 2 0 0 1 47.5 77.7 V86 A2.5 2.5 0 0 1 45 88.5 H27 A2.5 2.5 0 0 1 24.5 86 V75.5 A2 2 0 0 1 26.5 73.5 Z"
              fill={`url(#${id("drop-folder")})`}
            />
            <rect
              x="24.5"
              y="78"
              width="23"
              height="10.5"
              rx="2.4"
              fill="#72bcff"
              fillOpacity="0.45"
            />
          </g>
        </g>

        <g className="brand-drop-motes">
          <circle
            className="brand-drop-mote is-a"
            cx="57"
            cy="22"
            r="3"
            fill="#9ccfff"
            opacity="0.72"
          />
          <circle
            className="brand-drop-mote is-b"
            cx="50"
            cy="13"
            r="1.8"
            fill="#c6d6f0"
            opacity="0.68"
          />
          <circle
            className="brand-drop-mote is-c"
            cx="127"
            cy="21"
            r="2.8"
            fill="#9ccfff"
            opacity="0.68"
          />
          <circle
            className="brand-drop-mote is-b"
            cx="134"
            cy="30"
            r="1.9"
            fill="var(--accent)"
            opacity="0.52"
          />
        </g>
      </svg>
    );
  }

  if (kind === "clean") {
    return (
      <svg
        className={cn("brand-illustration is-clean", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("clean-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#30d158" stopOpacity="0.14" />
            <stop offset="60%" stopColor="#007aff" stopOpacity="0.06" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle cx="92" cy="78" r="64" fill={`url(#${id("clean-halo")})`} />
        <ellipse
          cx="90"
          cy="134"
          rx="32"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={86}
          y={94}
          scale={0.114}
          ears="signature"
          eyes="happy"
          blush
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <circle cx="144" cy="34" r="14" fill="#30d158" />
          <path
            d="M138 34.2 L142.2 38.4 L150.5 30"
            stroke="#ffffff"
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </g>
        <circle cx="38" cy="54" r="3" fill="#9ccfff" opacity="0.55" />
        <circle cx="46" cy="44" r="1.8" fill="#c6d6f0" opacity="0.65" />
        <circle cx="144" cy="96" r="2.4" fill="#30d158" opacity="0.42" />
      </svg>
    );
  }

  if (kind === "history") {
    return (
      <svg
        className={cn("brand-illustration is-history", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("hist-halo")} cx="52%" cy="48%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.1" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id={id("clock-face")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#eaf3ff" />
            <stop offset="100%" stopColor="#cfe2fb" />
          </linearGradient>
        </defs>

        <circle cx="94" cy="76" r="62" fill={`url(#${id("hist-halo")})`} />

        <path
          d="M26 124 H158"
          stroke="var(--border-strong)"
          strokeWidth="1.6"
          strokeDasharray="4 5"
          strokeLinecap="round"
          opacity="0.7"
        />
        <circle
          cx="44"
          cy="124"
          r="4.5"
          fill="var(--surface)"
          stroke="var(--border-strong)"
          strokeWidth="1.8"
        />
        <circle
          cx="92"
          cy="124"
          r="4.5"
          fill="var(--surface)"
          stroke="var(--accent)"
          strokeWidth="1.8"
          strokeOpacity="0.65"
        />
        <circle
          cx="140"
          cy="124"
          r="4.5"
          fill="var(--surface)"
          stroke="var(--border-strong)"
          strokeWidth="1.8"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <circle
            cx="132"
            cy="52"
            r="23"
            fill={`url(#${id("clock-face")})`}
            stroke="#ffffff"
            strokeOpacity="0.7"
            strokeWidth="1.5"
          />
          <circle
            cx="132"
            cy="52"
            r="17"
            fill="none"
            stroke="var(--accent)"
            strokeOpacity="0.28"
            strokeWidth="1.2"
            strokeDasharray="2 4"
          />
          <path
            d="M132 41 V52 L140 57"
            stroke="#007aff"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <circle cx="132" cy="52" r="2.2" fill="#0b2149" />
        </g>

        <ellipse
          cx="78"
          cy="119"
          rx="28"
          ry="4"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={74}
          y={85}
          scale={0.104}
          rotate={-4}
          ears="signature"
          eyes="right"
        />
      </svg>
    );
  }

  if (kind === "duplicates") {
    const twinId = (name: string) => `${uid}-twin-${name}`;
    return (
      <svg
        className={cn("brand-illustration is-duplicates", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} tint="white" />
          <BunnyDefs id={twinId} tint="blue" />
          <radialGradient id={id("dup-halo")} cx="50%" cy="52%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.12" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id={id("dup-file-back")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#e4f0ff" />
            <stop offset="100%" stopColor="#c7dffc" />
          </linearGradient>
          <linearGradient
            id={id("dup-file-front")}
            x1="0%"
            y1="0%"
            x2="100%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#f7faff" />
            <stop offset="100%" stopColor="#dfecff" />
          </linearGradient>
        </defs>

        <circle cx="92" cy="80" r="62" fill={`url(#${id("dup-halo")})`} />

        <ellipse
          cx="92"
          cy="139"
          rx="36"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={twinId}
          x={116}
          y={68}
          scale={0.088}
          rotate={6}
          ears="signature"
          eyes="left"
        />
        <BunnyMascot
          id={id}
          x={66}
          y={74}
          scale={0.094}
          rotate={-5}
          ears="signature"
          eyes="right"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <g transform="rotate(-8 78 110)">
            <path
              d="M62 96 A7 7 0 0 1 69 89 H86 L95 98 V124 A7 7 0 0 1 88 131 H69 A7 7 0 0 1 62 124 Z"
              fill={`url(#${id("dup-file-back")})`}
              stroke="#ffffff"
              strokeOpacity="0.82"
              strokeWidth="1.3"
            />
            <path d="M86 89 V95 A3 3 0 0 0 89 98 H95 Z" fill="#b0cff8" />
            <rect
              x="68.5"
              y="103"
              width="12"
              height="3.2"
              rx="1.6"
              fill="#007aff"
              opacity="0.85"
            />
            <rect
              x="68.5"
              y="109.5"
              width="18.5"
              height="2.6"
              rx="1.3"
              fill="#7ab4ff"
            />
            <rect
              x="68.5"
              y="115"
              width="14.5"
              height="2.6"
              rx="1.3"
              fill="#9ec7ff"
            />
          </g>

          <g transform="rotate(6 105 113)">
            <path
              d="M89 99 A7 7 0 0 1 96 92 H113 L122 101 V127 A7 7 0 0 1 115 134 H96 A7 7 0 0 1 89 127 Z"
              fill={`url(#${id("dup-file-front")})`}
              stroke="#ffffff"
              strokeOpacity="0.9"
              strokeWidth="1.4"
            />
            <path d="M113 92 V98 A3 3 0 0 0 116 101 H122 Z" fill="#c5ddfc" />
            <rect
              x="95.5"
              y="106"
              width="12"
              height="3.2"
              rx="1.6"
              fill="#007aff"
            />
            <rect
              x="95.5"
              y="112.5"
              width="18.5"
              height="2.6"
              rx="1.3"
              fill="#7ab4ff"
            />
            <rect
              x="95.5"
              y="118"
              width="14.5"
              height="2.6"
              rx="1.3"
              fill="#a8cdff"
            />
          </g>
        </g>
      </svg>
    );
  }

  if (kind === "search-empty") {
    return (
      <svg
        className={cn("brand-illustration is-search-empty", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("lens-fill")} cx="35%" cy="30%" r="70%">
            <stop offset="0%" stopColor="#ffffff" stopOpacity="0.65" />
            <stop offset="55%" stopColor="#7bc2ff" stopOpacity="0.22" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0.16" />
          </radialGradient>
          <linearGradient id={id("handle")} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#1b8dff" />
            <stop offset="100%" stopColor="#0b2149" />
          </linearGradient>
          <radialGradient id={id("search-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle cx="90" cy="78" r="62" fill={`url(#${id("search-halo")})`} />
        <ellipse
          cx="86"
          cy="134"
          rx="32"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={82}
          y={94}
          scale={0.11}
          rotate={-8}
          ears="signature"
          eyes="curious"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <line
            x1="120"
            y1="103"
            x2="144"
            y2="127"
            stroke={`url(#${id("handle")})`}
            strokeWidth="9"
            strokeLinecap="round"
          />
          <circle
            cx="104"
            cy="87"
            r="23"
            fill={`url(#${id("lens-fill")})`}
            stroke="#007aff"
            strokeWidth="3.6"
          />
          <path
            d="M91 77 A16 16 0 0 1 106 70"
            stroke="#ffffff"
            strokeWidth="2.8"
            strokeLinecap="round"
            opacity="0.85"
          />
        </g>

        <circle cx="28" cy="36" r="10" fill="#e6effc" opacity="0.92" />
        <text
          x="28"
          y="40.5"
          textAnchor="middle"
          fontFamily="var(--font-ui)"
          fontSize="12"
          fontWeight="700"
          fill="#007aff"
        >
          ?
        </text>
        <circle cx="38" cy="50" r="2.1" fill="#9ccfff" opacity="0.7" />
      </svg>
    );
  }

  if (kind === "dev-runtimes") {
    return (
      <svg
        className={cn(
          "brand-illustration is-dev-runtimes",
          animated && "is-animated",
          className,
        )}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("dev-halo")} cx="52%" cy="52%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle
          className="brand-dev-halo"
          cx="94"
          cy="78"
          r="62"
          fill={`url(#${id("dev-halo")})`}
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <g className="brand-dev-cube is-a">
            <g transform="translate(106 78)">
              <polygon
                points="24,0 48,13 24,26 0,13"
                fill="#e4f0ff"
                stroke="#007aff"
                strokeOpacity="0.4"
                strokeWidth="1.3"
              />
              <polygon
                points="0,13 24,26 24,52 0,39"
                fill="#cfe3fd"
                stroke="#007aff"
                strokeOpacity="0.4"
                strokeWidth="1.3"
              />
              <polygon
                points="48,13 24,26 24,52 48,39"
                fill="#b5d4fb"
                stroke="#007aff"
                strokeOpacity="0.4"
                strokeWidth="1.3"
              />
            </g>
          </g>
          <g className="brand-dev-cube is-b">
            <g transform="translate(120 44)">
              <polygon
                points="16,0 32,9 16,18 0,9"
                fill="#6ebaff"
                fillOpacity="0.45"
                stroke="#007aff"
                strokeOpacity="0.65"
                strokeWidth="1.3"
              />
              <polygon
                points="0,9 16,18 16,35 0,26"
                fill="#007aff"
                fillOpacity="0.24"
                stroke="#007aff"
                strokeOpacity="0.65"
                strokeWidth="1.3"
              />
              <polygon
                points="32,9 16,18 16,35 32,26"
                fill="#007aff"
                fillOpacity="0.38"
                stroke="#007aff"
                strokeOpacity="0.65"
                strokeWidth="1.3"
              />
            </g>
          </g>
          <g className="brand-dev-badge">
            <rect
              x="96"
              y="22"
              width="36"
              height="20"
              rx="10"
              fill="#0b2149"
              opacity="0.9"
            />
            <text
              x="114"
              y="35.5"
              textAnchor="middle"
              fontFamily="var(--font-mono)"
              fontSize="10"
              fontWeight="600"
              fill="#61b3ff"
            >
              {"</>"}
            </text>
          </g>
        </g>

        <ellipse
          cx="70"
          cy="132"
          rx="28"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={68}
          y={95}
          scale={0.104}
          ears="alert"
          eyes="right"
        />
      </svg>
    );
  }

  if (kind === "rules") {
    return (
      <svg
        className={cn("brand-illustration is-rules", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("rules-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle cx="92" cy="76" r="62" fill={`url(#${id("rules-halo")})`} />

        <path
          d="M36 92 A58 58 0 0 1 114 26"
          stroke="var(--accent)"
          strokeOpacity="0.34"
          strokeWidth="1.6"
          strokeDasharray="4 4"
          strokeLinecap="round"
          fill="none"
        />
        <path
          d="M108 22 L115.5 26 L110 32.5"
          stroke="var(--accent)"
          strokeOpacity="0.55"
          strokeWidth="1.8"
          strokeLinecap="round"
          strokeLinejoin="round"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <rect
            x="100"
            y="44"
            width="56"
            height="58"
            rx="12"
            fill="#f5f9ff"
            stroke="#c6d6f0"
            strokeWidth="1.3"
          />
          <rect x="110" y="57" width="24" height="5" rx="2.5" fill="#9bb8e3" />
          <rect x="110" y="69" width="28" height="12" rx="6" fill="#007aff" />
          <circle cx="132" cy="75" r="4.2" fill="#ffffff" />
          <rect
            x="110"
            y="87"
            width="34"
            height="4.5"
            rx="2.2"
            fill="#d1dff4"
          />
          <circle cx="150" cy="46" r="11" fill="#007aff" />
          <path
            d="M150 41.5 V50.5 M145.5 46 H154.5"
            stroke="#ffffff"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
        </g>

        <ellipse
          cx="70"
          cy="132"
          rx="28"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={68}
          y={95}
          scale={0.104}
          ears="signature"
          eyes="right"
        />
      </svg>
    );
  }

  if (kind === "compare") {
    return (
      <svg
        className={cn("brand-illustration is-compare", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("cmp-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle cx="92" cy="78" r="62" fill={`url(#${id("cmp-halo")})`} />

        <BunnyMascot
          id={id}
          x={58}
          y={66}
          scale={0.088}
          ears="signature"
          eyes="right"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <rect
            x="22"
            y="72"
            width="58"
            height="58"
            rx="12"
            fill="#eaf2ff"
            stroke="#ffffff"
            strokeOpacity="0.8"
            strokeWidth="1.4"
          />
          <circle
            cx="51"
            cy="101"
            r="16"
            stroke="#c6d6f0"
            strokeWidth="6"
            fill="none"
          />
          <path
            d="M51 85 A16 16 0 0 1 67 101"
            stroke="#007aff"
            strokeWidth="6"
            strokeLinecap="round"
            fill="none"
          />
          <path
            d="M67 101 A16 16 0 0 1 51 117"
            stroke="#30d158"
            strokeWidth="6"
            strokeLinecap="round"
            fill="none"
          />
        </g>

        <path
          d="M86 101 H98 M89.5 97.5 L86 101 L89.5 104.5 M94.5 97.5 L98 101 L94.5 104.5"
          stroke="var(--accent)"
          strokeWidth="1.8"
          strokeLinecap="round"
          strokeLinejoin="round"
          opacity="0.85"
        />

        <rect
          x="104"
          y="72"
          width="58"
          height="58"
          rx="12"
          fill="var(--accent)"
          fillOpacity="0.05"
          stroke="var(--accent)"
          strokeOpacity="0.38"
          strokeWidth="1.6"
          strokeDasharray="5 5"
        />
        <circle
          cx="133"
          cy="101"
          r="14"
          stroke="var(--accent)"
          strokeOpacity="0.22"
          strokeWidth="2"
          strokeDasharray="3 4"
          fill="none"
        />
      </svg>
    );
  }

  if (kind === "no-changes") {
    return (
      <svg
        className={cn("brand-illustration is-no-changes", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("same-halo")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.1" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle cx="92" cy="78" r="62" fill={`url(#${id("same-halo")})`} />

        <BunnyMascot
          id={id}
          x={92}
          y={64}
          scale={0.092}
          ears="signature"
          eyes="default"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <rect
            x="18"
            y="74"
            width="56"
            height="56"
            rx="12"
            fill="#eaf2ff"
            stroke="#ffffff"
            strokeOpacity="0.82"
            strokeWidth="1.4"
          />
          <circle
            cx="46"
            cy="102"
            r="15"
            stroke="#c6d6f0"
            strokeWidth="5.5"
            fill="none"
          />
          <path
            d="M46 87 A15 15 0 0 1 61 102"
            stroke="#007aff"
            strokeWidth="5.5"
            strokeLinecap="round"
            fill="none"
          />
          <path
            d="M61 102 A15 15 0 0 1 46 117"
            stroke="#5ac8fa"
            strokeWidth="5.5"
            strokeLinecap="round"
            fill="none"
          />

          <rect
            x="110"
            y="74"
            width="56"
            height="56"
            rx="12"
            fill="#eaf2ff"
            stroke="#ffffff"
            strokeOpacity="0.82"
            strokeWidth="1.4"
          />
          <circle
            cx="138"
            cy="102"
            r="15"
            stroke="#c6d6f0"
            strokeWidth="5.5"
            fill="none"
          />
          <path
            d="M138 87 A15 15 0 0 1 153 102"
            stroke="#007aff"
            strokeWidth="5.5"
            strokeLinecap="round"
            fill="none"
          />
          <path
            d="M153 102 A15 15 0 0 1 138 117"
            stroke="#5ac8fa"
            strokeWidth="5.5"
            strokeLinecap="round"
            fill="none"
          />
        </g>

        <g filter={`url(#${id("prop-shadow")})`}>
          <circle
            cx="92"
            cy="102"
            r="11"
            fill="#ffffff"
            stroke="#d4e2f7"
            strokeWidth="1.2"
          />
          <line
            x1="87.5"
            y1="99.5"
            x2="96.5"
            y2="99.5"
            stroke="#007aff"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
          <line
            x1="87.5"
            y1="104.5"
            x2="96.5"
            y2="104.5"
            stroke="#007aff"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
        </g>
      </svg>
    );
  }

  if (kind === "error") {
    return (
      <svg
        className={cn("brand-illustration is-error", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("err-halo")} cx="52%" cy="48%" r="52%">
            <stop offset="0%" stopColor="#ff9500" stopOpacity="0.12" />
            <stop offset="100%" stopColor="#ff9500" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id={id("warn-badge")}
            x1="15%"
            y1="0%"
            x2="85%"
            y2="100%"
          >
            <stop offset="0%" stopColor="#ffb340" />
            <stop offset="100%" stopColor="#ff7b29" />
          </linearGradient>
        </defs>

        <circle cx="92" cy="76" r="62" fill={`url(#${id("err-halo")})`} />

        <ellipse
          cx="84"
          cy="134"
          rx="32"
          ry="4.5"
          fill={`url(#${id("ground")})`}
        />

        <BunnyMascot
          id={id}
          x={82}
          y={97}
          scale={0.11}
          rotate={-3}
          ears="signature"
          eyes="up-right"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <path
            d="M140.2 22.8 C141.9 19.8 146.1 19.8 147.8 22.8 L159.9 43.7 C161.6 46.7 159.4 50.4 156 50.4 L132 50.4 C128.6 50.4 126.4 46.7 128.1 43.7 Z"
            fill={`url(#${id("warn-badge")})`}
          />
          <line
            x1="144"
            y1="30.2"
            x2="144"
            y2="38.6"
            stroke="#ffffff"
            strokeWidth="2.8"
            strokeLinecap="round"
          />
          <circle cx="144" cy="44.1" r="1.75" fill="#ffffff" />
        </g>

        <circle cx="38" cy="56" r="2.2" fill="#8fb8ee" opacity="0.45" />
        <circle cx="144" cy="106" r="2" fill="#ff9500" opacity="0.45" />
      </svg>
    );
  }

  if (kind === "desktop-only") {
    return (
      <svg
        className={cn("brand-illustration is-desktop-only", className)}
        viewBox="0 0 184 152"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <BunnyDefs id={id} />
          <radialGradient id={id("desk-halo")} cx="50%" cy="54%" r="50%">
            <stop offset="0%" stopColor="#007aff" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
          </radialGradient>
          <linearGradient id={id("screen")} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#e8f2ff" />
            <stop offset="100%" stopColor="#c8defb" />
          </linearGradient>
        </defs>

        <circle cx="92" cy="80" r="62" fill={`url(#${id("desk-halo")})`} />

        <BunnyMascot
          id={id}
          x={90}
          y={66}
          scale={0.092}
          ears="signature"
          eyes="default"
        />

        <g filter={`url(#${id("prop-shadow")})`}>
          <rect
            x="36"
            y="66"
            width="112"
            height="62"
            rx="10"
            fill="#f7faff"
            stroke="#c6d6f0"
            strokeWidth="1.5"
          />
          <rect
            x="43"
            y="77"
            width="98"
            height="44"
            rx="5"
            fill={`url(#${id("screen")})`}
          />
          <circle cx="47" cy="72" r="2" fill="#ff6961" opacity="0.75" />
          <circle cx="53.5" cy="72" r="2" fill="#ffaa33" opacity="0.75" />
          <circle cx="60" cy="72" r="2" fill="#30d158" opacity="0.75" />
          <rect
            x="56"
            y="91"
            width="42"
            height="5"
            rx="2.5"
            fill="#007aff"
            opacity="0.45"
          />
          <rect
            x="56"
            y="101"
            width="64"
            height="4.5"
            rx="2.2"
            fill="#ffffff"
            opacity="0.85"
          />
          <rect x="24" y="128" width="136" height="6" rx="3" fill="#c6d6f0" />
        </g>
      </svg>
    );
  }

  return (
    <svg
      className={cn("brand-illustration is-cloud-missing", className)}
      viewBox="0 0 184 152"
      fill="none"
      aria-hidden="true"
    >
      <defs>
        <BunnyDefs id={id} />
        <radialGradient id={id("cloud-halo")} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#007aff" stopOpacity="0.12" />
          <stop offset="100%" stopColor="#007aff" stopOpacity="0" />
        </radialGradient>
      </defs>

      <circle cx="92" cy="78" r="62" fill={`url(#${id("cloud-halo")})`} />
      <ellipse
        cx="78"
        cy="132"
        rx="28"
        ry="4.5"
        fill={`url(#${id("ground")})`}
      />

      <BunnyMascot
        id={id}
        x={76}
        y={96}
        scale={0.104}
        ears="signature"
        eyes="up-right"
      />

      <g transform="translate(8 -6)" filter={`url(#${id("prop-shadow")})`}>
        <path
          d="M114 58 H144 A10 10 0 0 0 145 38.2 A14 14 0 0 0 118.2 35 A11.5 11.5 0 0 0 114 58 Z"
          fill="#d9ebff"
          stroke="#ffffff"
          strokeOpacity="0.75"
          strokeWidth="1.3"
        />
        <line
          x1="115"
          y1="26"
          x2="147"
          y2="58"
          stroke="#007aff"
          strokeWidth="2.8"
          strokeLinecap="round"
        />
      </g>

      <circle cx="32" cy="48" r="2.2" fill="var(--accent)" opacity="0.48" />
    </svg>
  );
}
