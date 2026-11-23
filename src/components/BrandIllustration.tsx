import { cn } from "@/lib/format";

export type BrandIllustrationKind = "drop" | "clean" | "history" | "sweep";

interface Props {
  kind: BrandIllustrationKind;
  className?: string;
}

export default function BrandIllustration({ kind, className }: Props) {
  if (kind === "sweep") {
    return (
      <svg
        className={cn("brand-illustration is-sweep", className)}
        viewBox="0 0 220 148"
        fill="none"
        aria-hidden="true"
      >
        <defs>
          <radialGradient id="db-sweep-glow" cx="50%" cy="50%" r="50%">
            <stop
              offset="0%"
              stopColor="var(--brand-cyan)"
              stopOpacity="0.24"
            />
            <stop
              offset="68%"
              stopColor="var(--brand-cyan)"
              stopOpacity="0.05"
            />
            <stop offset="100%" stopColor="var(--brand-cyan)" stopOpacity="0" />
          </radialGradient>
          <linearGradient
            id="db-sweep-arc"
            x1="118"
            y1="74"
            x2="182"
            y2="26"
            gradientUnits="userSpaceOnUse"
          >
            <stop
              offset="0%"
              stopColor="var(--brand-cyan)"
              stopOpacity="0.32"
            />
            <stop offset="100%" stopColor="var(--brand-cyan)" stopOpacity="0" />
          </linearGradient>
        </defs>
        <circle cx="118" cy="74" r="68" fill="url(#db-sweep-glow)" />
        <circle
          cx="118"
          cy="74"
          r="60"
          stroke="var(--border-strong)"
          strokeWidth="1"
          strokeDasharray="3 5"
          opacity="0.7"
        />
        <circle
          cx="118"
          cy="74"
          r="42"
          stroke="var(--border-strong)"
          strokeWidth="1"
          opacity="0.65"
        />
        <circle
          cx="118"
          cy="74"
          r="24"
          stroke="var(--accent)"
          strokeWidth="1.25"
          strokeOpacity="0.45"
        />
        <g className="brand-sweep-rotor">
          <path
            d="M118 74 L118 14 A60 60 0 0 1 174 52 Z"
            fill="url(#db-sweep-arc)"
          />
          <line
            x1="118"
            y1="74"
            x2="118"
            y2="14"
            stroke="var(--accent)"
            strokeWidth="1.6"
            strokeLinecap="round"
            opacity="0.85"
          />
        </g>
        <g className="brand-sweep-streaks">
          <rect
            x="20"
            y="60"
            width="28"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
            opacity="0.9"
          />
          <rect
            x="10"
            y="70"
            width="34"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
            opacity="0.62"
          />
          <rect
            x="26"
            y="80"
            width="20"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
            opacity="0.38"
          />
        </g>
        <circle
          cx="118"
          cy="74"
          r="11"
          className="brand-sweep-core"
          stroke="var(--accent)"
          strokeWidth="1.8"
        />
        <path
          d="M118 68 L119.6 72.4 L124 74 L119.6 75.6 L118 80 L116.4 75.6 L112 74 L116.4 72.4 Z"
          fill="var(--accent)"
        />
        <g className="brand-sweep-blip is-a">
          <circle
            cx="155"
            cy="48"
            r="8"
            fill="var(--brand-orange)"
            opacity="0.18"
          />
          <circle cx="155" cy="48" r="3.6" fill="var(--brand-orange)" />
        </g>
        <g className="brand-sweep-blip is-b">
          <circle cx="88" cy="102" r="7" fill="var(--accent)" opacity="0.18" />
          <circle cx="88" cy="102" r="3.2" fill="var(--accent)" />
        </g>
        <g className="brand-sweep-blip is-c">
          <circle
            cx="160"
            cy="103"
            r="6"
            fill="var(--positive)"
            opacity="0.2"
          />
          <circle cx="160" cy="103" r="2.8" fill="var(--positive)" />
        </g>
        <path
          d="M188 26 L189.6 29.8 L193.4 31.4 L189.6 33 L188 36.8 L186.4 33 L182.6 31.4 L186.4 29.8 Z"
          fill="var(--brand-orange)"
          opacity="0.85"
        />
        <circle cx="66" cy="36" r="2.2" fill="var(--accent)" opacity="0.6" />
      </svg>
    );
  }

  if (kind === "drop") {
    return (
      <svg
        className={cn("brand-illustration is-drop", className)}
        viewBox="0 0 104 56"
        fill="none"
        aria-hidden="true"
      >
        <g className="brand-ill-streaks">
          <rect
            x="20"
            y="18"
            width="18"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
          />
          <rect
            x="14"
            y="26"
            width="22"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
            opacity="0.72"
          />
          <rect
            x="24"
            y="34"
            width="14"
            height="4"
            rx="2"
            fill="var(--brand-orange)"
            opacity="0.45"
          />
        </g>
        <g className="brand-ill-folder">
          <path
            d="M44 15C44 12.8 45.8 11 48 11H58L62 15H86C88.2 15 90 16.8 90 19V41C90 43.2 88.2 45 86 45H48C45.8 45 44 43.2 44 41V15Z"
            className="brand-ill-fill"
            stroke="var(--accent)"
            strokeWidth="2"
          />
          <path
            d="M67 23V35M67 35L62 30M67 35L72 30"
            stroke="var(--accent-text)"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </g>
      </svg>
    );
  }

  if (kind === "clean") {
    return (
      <svg
        className={cn("brand-illustration is-clean", className)}
        viewBox="0 0 120 84"
        fill="none"
        aria-hidden="true"
      >
        <circle cx="60" cy="44" r="30" className="brand-ill-halo" />
        <circle
          cx="60"
          cy="44"
          r="24"
          stroke="var(--positive)"
          strokeWidth="1.5"
          strokeDasharray="4 4"
          opacity="0.55"
        />
        <path
          d="M50 44.5L57 51.5L71.5 36.5"
          stroke="var(--positive)"
          strokeWidth="2.8"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <g className="brand-ill-sparkles">
          <path
            d="M93 22L94.8 26.2L99 28L94.8 29.8L93 34L91.2 29.8L87 28L91.2 26.2L93 22Z"
            fill="var(--accent)"
          />
          <path
            d="M27 52L28.3 55L31.3 56.3L28.3 57.6L27 60.6L25.7 57.6L22.7 56.3L25.7 55L27 52Z"
            fill="var(--brand-orange)"
          />
          <circle
            cx="88"
            cy="58"
            r="2.4"
            fill="var(--positive)"
            opacity="0.7"
          />
          <circle cx="31" cy="26" r="2" fill="var(--accent)" opacity="0.6" />
        </g>
      </svg>
    );
  }

  return (
    <svg
      className={cn("brand-illustration is-history", className)}
      viewBox="0 0 120 84"
      fill="none"
      aria-hidden="true"
    >
      <circle cx="60" cy="42" r="28" className="brand-ill-halo" />
      <path
        d="M20 54C32 54 38 38 52 40C66 42 70 28 84 30C92 31 97 26 102 22"
        stroke="var(--accent)"
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      <circle
        cx="52"
        cy="40"
        r="3"
        fill="var(--surface)"
        stroke="var(--accent)"
        strokeWidth="2"
      />
      <circle
        cx="84"
        cy="30"
        r="3"
        fill="var(--surface)"
        stroke="var(--accent)"
        strokeWidth="2"
      />
      <circle cx="102" cy="22" r="4" fill="var(--brand-orange)" />
      <line
        x1="20"
        y1="62"
        x2="100"
        y2="62"
        stroke="var(--border-strong)"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeDasharray="3 4"
      />
    </svg>
  );
}
