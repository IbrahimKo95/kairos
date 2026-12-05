// Icônes au trait, 24×24, couleur héritée (currentColor).
import type { ReactNode, SVGProps } from "react";

type P = SVGProps<SVGSVGElement> & { size?: number };

function Svg({ size = 19, children, ...rest }: P & { children: ReactNode }) {
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.9}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...rest}
    >
      {children}
    </svg>
  );
}

export const IconClips = (p: P) => (
  <Svg {...p}>
    <rect x="3" y="5" width="18" height="14" rx="3" />
    <path d="M10 9.5v5l4-2.5z" />
  </Svg>
);
export const IconSessions = (p: P) => (
  <Svg {...p}>
    <rect x="4" y="5" width="16" height="15" rx="3" />
    <path d="M4 10h16M9 3v4M15 3v4" />
  </Svg>
);
export const IconGames = (p: P) => (
  <Svg {...p}>
    <path d="M6 12h4M8 10v4M15 11h.01M18 13h.01" />
    <path d="M17.3 5H6.7a4 4 0 0 0-4 3.6L2 15a3 3 0 0 0 5.3 2l1.2-1.5h7l1.2 1.5A3 3 0 0 0 22 15l-.7-6.4A4 4 0 0 0 17.3 5z" />
  </Svg>
);
export const IconSettings = (p: P) => (
  <Svg {...p}>
    <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
    <circle cx="16" cy="7" r="2" />
    <circle cx="10" cy="17" r="2" />
  </Svg>
);
export const IconSearch = (p: P) => (
  <Svg size={17} strokeWidth={2} {...p}>
    <circle cx="11" cy="11" r="6.5" />
    <path d="M20 20l-4-4" />
  </Svg>
);
export const IconBack = (p: P) => (
  <Svg size={18} strokeWidth={2} {...p}>
    <path d="M15 5l-7 7 7 7" />
  </Svg>
);
export const IconExport = (p: P) => (
  <Svg size={17} strokeWidth={2.2} {...p}>
    <path d="M12 4v11M7 10l5 5 5-5M5 20h14" />
  </Svg>
);
export const IconCopy = (p: P) => (
  <Svg size={17} strokeWidth={2} {...p}>
    <rect x="8" y="8" width="12" height="12" rx="2.5" />
    <path d="M16 8V6.5A2.5 2.5 0 0 0 13.5 4h-7A2.5 2.5 0 0 0 4 6.5v7A2.5 2.5 0 0 0 6.5 16H8" />
  </Svg>
);
export const IconLink = (p: P) => (
  <Svg size={17} strokeWidth={2} {...p}>
    <path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1" />
    <path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1" />
  </Svg>
);
export const IconFolder = (p: P) => (
  <Svg size={16} strokeWidth={2} {...p}>
    <path d="M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2h7.5A2.5 2.5 0 0 1 21 9.5v7a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 16.5z" />
  </Svg>
);
export const IconTrash = (p: P) => (
  <Svg size={16} strokeWidth={2} {...p}>
    <path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" />
  </Svg>
);
export const IconEdit = (p: P) => (
  <Svg size={16} strokeWidth={2} {...p}>
    <path d="M4 20h4L19 9l-4-4L4 16z" />
  </Svg>
);
export const IconFullscreen = (p: P) => (
  <Svg size={18} strokeWidth={2} {...p}>
    <path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />
  </Svg>
);
export const IconVolume = ({ muted, ...p }: P & { muted?: boolean }) => (
  <Svg size={18} strokeWidth={2} {...p}>
    <path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z" />
    {muted ? <path d="M16 9.5l5 5M21 9.5l-5 5" /> : <path d="M16 9a4.5 4.5 0 0 1 0 6M18.5 6.5a8 8 0 0 1 0 11" />}
  </Svg>
);
export const IconPlus = (p: P) => (
  <Svg size={24} strokeWidth={2} {...p}>
    <path d="M12 5v14M5 12h14" />
  </Svg>
);
export const IconCheck = (p: P) => (
  <Svg size={14} strokeWidth={3} {...p}>
    <path d="M5 12l5 5 9-10" />
  </Svg>
);

export function IconPlay({ size = 30, color = "currentColor" }: { size?: number; color?: string }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d="M8 5.5v13l10.5-6.5z" fill={color} />
    </svg>
  );
}

export function IconPause({ size = 16 }: { size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d="M8 5v14M16 5v14" stroke="currentColor" strokeWidth={3} strokeLinecap="round" />
    </svg>
  );
}

/** Logo validé : K avec le point ambre. */
export function Logo({ size = 30 }: { size?: number }) {
  return (
    <svg viewBox="0 0 100 100" width={size} height={size} aria-hidden="true">
      <path d="M28 16V84M55 40L75 18M55 60L77 84" stroke="#F5F5F7" strokeWidth={11} fill="none" strokeLinecap="round" />
      <circle cx="44" cy="50" r="11" fill="#FF8A4C" />
    </svg>
  );
}
