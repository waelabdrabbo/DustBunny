import {
  CpuIcon,
  CubeIcon,
  HammerIcon,
  HardDrivesIcon,
  PackageIcon,
} from "@phosphor-icons/react";
import type { ReactNode } from "react";
import type { RuntimeKind } from "@/lib/types";

interface Props {
  runtime: RuntimeKind;
}

const glyphs: Record<RuntimeKind, ReactNode> = {
  ollama: (
    <svg viewBox="0 0 16 16" fill="currentColor" focusable="false">
      <rect x="3.9" y="0.3" width="2.1" height="6.4" rx="1.05" />
      <rect x="10" y="0.3" width="2.1" height="6.4" rx="1.05" />
      <path
        fillRule="evenodd"
        d="M8 3.4a4.9 4.9 0 0 1 4.9 4.9v1.3a4.9 4.9 0 0 1-9.8 0V8.3A4.9 4.9 0 0 1 8 3.4ZM6 6.9a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm4 0a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z"
      />
      <rect x="5.9" y="9.6" width="4.2" height="4.3" rx="2.1" />
    </svg>
  ),
  lm_studio: (
    <svg viewBox="0 0 16 16" fill="currentColor" focusable="false">
      <path
        fillRule="evenodd"
        d="M4.2 2.2h7.6a2.6 2.6 0 0 1 2.6 2.6v3.5a2.6 2.6 0 0 1-2.6 2.6H6.6l-3.4 2.5a.9.9 0 0 1-1.4-.8v-1.9A2.6 2.6 0 0 1 .8 8.3V4.8a2.6 2.6 0 0 1 2.6-2.6Zm1 3.2a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm3.4 0a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z"
      />
    </svg>
  ),
  hugging_face: (
    <svg viewBox="0 0 16 16" fill="currentColor" focusable="false">
      <rect x="0.4" y="8.2" width="3" height="3.5" rx="1.5" />
      <rect x="12.6" y="8.2" width="3" height="3.5" rx="1.5" />
      <path
        fillRule="evenodd"
        d="M8 1.9a5.1 5.1 0 1 1 0 10.2A5.1 5.1 0 0 1 8 1.9ZM6.25 4.7a.95.95 0 1 0 0 1.9.95.95 0 0 0 0-1.9Zm3.5 0a.95.95 0 1 0 0 1.9.95.95 0 0 0 0-1.9Z"
      />
      <path d="M5.1 8.2h5.8a2.9 2.9 0 0 1-5.8 0Z" />
    </svg>
  ),
  comfy_ui: (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeWidth={1.5}
      focusable="false"
    >
      <rect
        x="1.4"
        y="2.1"
        width="5"
        height="3.9"
        rx="1.3"
        fill="currentColor"
        stroke="none"
      />
      <rect
        x="9.6"
        y="2.1"
        width="5"
        height="3.9"
        rx="1.3"
        fill="currentColor"
        stroke="none"
      />
      <rect
        x="5.5"
        y="10"
        width="5"
        height="3.9"
        rx="1.3"
        fill="currentColor"
        stroke="none"
      />
      <path d="M8 6v2.2" />
      <path d="M3.9 6v1.5a1.1 1.1 0 0 0 1.1 1.1h1.6" />
      <path d="M12.1 6v1.5a1.1 1.1 0 0 1-1.1 1.1H9.4" />
    </svg>
  ),
  docker: (
    <svg viewBox="0 0 16 16" fill="currentColor" focusable="false">
      <rect x="2.4" y="5.6" width="2" height="2" rx="0.4" />
      <rect x="4.85" y="5.6" width="2" height="2" rx="0.4" />
      <rect x="7.3" y="5.6" width="2" height="2" rx="0.4" />
      <rect x="9.75" y="5.6" width="2" height="2" rx="0.4" />
      <rect x="4.85" y="3.1" width="2" height="2" rx="0.4" />
      <rect x="7.3" y="3.1" width="2" height="2" rx="0.4" />
      <path d="M1 9.1h13.6a.6.6 0 0 1 .6.7c-.5 2.6-2.9 4.4-6.1 4.4H6.6A5.5 5.5 0 0 1 1.1 10a.6.6 0 0 1 .6-.9Z" />
    </svg>
  ),
  podman: (
    <svg viewBox="0 0 16 16" fill="currentColor" focusable="false">
      <path
        fillRule="evenodd"
        d="M8 1.7a4 4 0 1 1 0 8 4 4 0 0 1 0-8Zm-1.4 2.6a.85.85 0 1 0 0 1.7.85.85 0 0 0 0-1.7Zm2.8 0a.85.85 0 1 0 0 1.7.85.85 0 0 0 0-1.7Z"
      />
      <path d="M8 8.6c2.6 0 4.7 1.3 4.7 3.1 0 1.9-2.1 3.1-4.7 3.1s-4.7-1.2-4.7-3.1c0-1.8 2.1-3.1 4.7-3.1Z" />
      <rect x="1.1" y="7.7" width="1.9" height="3.6" rx="0.95" />
      <rect x="13" y="7.7" width="1.9" height="3.6" rx="0.95" />
    </svg>
  ),
  local_ai: <CpuIcon weight="fill" aria-hidden="true" />,
  orb_stack: <CubeIcon weight="fill" aria-hidden="true" />,
  colima: <CubeIcon weight="fill" aria-hidden="true" />,
  lima: <CubeIcon weight="fill" aria-hidden="true" />,
  rancher_desktop: <CubeIcon weight="fill" aria-hidden="true" />,
  wsl2: <HardDrivesIcon weight="fill" aria-hidden="true" />,
  xcode: <HammerIcon weight="fill" aria-hidden="true" />,
  package_manager: <PackageIcon weight="fill" aria-hidden="true" />,
};

/** The application a runtime belongs to, as a small mark beside its store. */
export default function RuntimeMark({ runtime }: Props) {
  return (
    <span className="runtimes-mark" data-runtime={runtime} aria-hidden="true">
      {glyphs[runtime]}
    </span>
  );
}
