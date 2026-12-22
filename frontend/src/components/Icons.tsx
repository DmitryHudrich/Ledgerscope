import type { SVGProps } from 'react';

type IconProps = SVGProps<SVGSVGElement> & { size?: number };

function Icon({ size = 14, children, ...rest }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.35}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...rest}
    >
      {children}
    </svg>
  );
}

export const IconSearch = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="7" cy="7" r="4.25" />
    <path d="M10.2 10.2 13.5 13.5" />
  </Icon>
);

export const IconZoomIn = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="7" cy="7" r="4.25" />
    <path d="M7 5.2v3.6M5.2 7h3.6M10.2 10.2 13.5 13.5" />
  </Icon>
);

export const IconZoomOut = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="7" cy="7" r="4.25" />
    <path d="M5.2 7h3.6M10.2 10.2 13.5 13.5" />
  </Icon>
);

export const IconFit = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 6V3.5a1 1 0 0 1 1-1H6M10 2.5h2.5a1 1 0 0 1 1 1V6M13.5 10v2.5a1 1 0 0 1-1 1H10M6 13.5H3.5a1 1 0 0 1-1-1V10" />
  </Icon>
);

export const IconFreeze = (p: IconProps) => (
  <Icon {...p}>
    <path d="M8 2v12M3.2 4.8l9.6 6.4M12.8 4.8l-9.6 6.4" />
  </Icon>
);

export const IconFlow = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2 8h11" />
    <path d="m9.8 5 3 3-3 3" />
  </Icon>
);

export const IconLabels = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 4.5h11M2.5 8h7M2.5 11.5h9" />
  </Icon>
);

export const IconUnpin = (p: IconProps) => (
  <Icon {...p}>
    <path d="M6 2.5h4l-.6 4 2.1 2.2H4.5L6.6 6.5z" />
    <path d="M8 8.7V13.5" />
  </Icon>
);

export const IconDownload = (p: IconProps) => (
  <Icon {...p}>
    <path d="M8 2.5v7.5M5.2 7.3 8 10.1l2.8-2.8M3 12.5h10" />
  </Icon>
);

export const IconClose = (p: IconProps) => (
  <Icon {...p}>
    <path d="m4 4 8 8M12 4l-8 8" />
  </Icon>
);

export const IconChevron = (p: IconProps) => (
  <Icon {...p}>
    <path d="m5 6.5 3 3 3-3" />
  </Icon>
);

export const IconSun = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="8" cy="8" r="3" />
    <path d="M8 1.5v1.3M8 13.2v1.3M14.5 8h-1.3M2.8 8H1.5M12.6 3.4l-.9.9M4.3 11.7l-.9.9M12.6 12.6l-.9-.9M4.3 4.3l-.9-.9" />
  </Icon>
);

export const IconMoon = (p: IconProps) => (
  <Icon {...p}>
    <path d="M13 9.6A5.6 5.6 0 0 1 6.4 3 5.6 5.6 0 1 0 13 9.6Z" />
  </Icon>
);

export const IconTable = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="3" width="11" height="10" rx="1" />
    <path d="M2.5 6.5h11M6.5 6.5V13" />
  </Icon>
);

export const IconCopy = (p: IconProps) => (
  <Icon {...p}>
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.2" />
    <path d="M10.5 5.5v-1a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h1" />
  </Icon>
);

export const IconTarget = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="8" cy="8" r="5.2" />
    <circle cx="8" cy="8" r="1.6" />
  </Icon>
);

export const IconPointer = (p: IconProps) => (
  <Icon {...p}>
    <path d="m3 2.5 9 5.2-4.1 1.1-2.1 3.7z" />
  </Icon>
);

export const IconText = (p: IconProps) => <Icon {...p}><path d="M3 3h10M8 3v10M5.5 13h5" /></Icon>;
export const IconArrow = (p: IconProps) => <Icon {...p}><path d="M2.5 13.5 13 3M8.8 3H13v4.2" /></Icon>;
export const IconLine = (p: IconProps) => <Icon {...p}><path d="m3 13 10-10" /></Icon>;
export const IconRectangle = (p: IconProps) => <Icon {...p}><rect x="2.5" y="3.5" width="11" height="9" rx=".8" /></Icon>;
export const IconEllipse = (p: IconProps) => <Icon {...p}><ellipse cx="8" cy="8" rx="5.5" ry="4.2" /></Icon>;
export const IconDiamond = (p: IconProps) => <Icon {...p}><path d="M8 2.2 13.6 8 8 13.8 2.4 8z" /></Icon>;
export const IconPencil = (p: IconProps) => <Icon {...p}><path d="m3 13 1.1-3.3L11.7 2l2.3 2.3-7.7 7.6zM10.5 3.2l2.3 2.3" /></Icon>;

export const IconFilter = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 4h11M4.5 8h7M6.5 12h3" />
  </Icon>
);

export const IconOverview = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="2.5" width="4.2" height="4.2" rx=".8" />
    <rect x="9.3" y="2.5" width="4.2" height="4.2" rx=".8" />
    <rect x="2.5" y="9.3" width="4.2" height="4.2" rx=".8" />
    <rect x="9.3" y="9.3" width="4.2" height="4.2" rx=".8" />
  </Icon>
);

export const IconAssets = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="6.2" cy="7.2" r="3.7" />
    <path d="M8.2 4.1a3.7 3.7 0 1 1-4.1 5.8M6.2 5.1v4.2M4.9 6.2h2a.9.9 0 0 1 0 1.8h-1.4a.9.9 0 0 0 0 1.8h2" />
  </Icon>
);

export const IconLegend = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="4" cy="4" r="1.2" />
    <circle cx="4" cy="8" r="1.2" />
    <rect x="2.8" y="10.8" width="2.4" height="2.4" rx=".5" />
    <path d="M7.5 4h6M7.5 8h6M7.5 12h6" />
  </Icon>
);

export const IconLogo = (p: IconProps) => (
  <Icon {...p} size={p.size ?? 20} strokeWidth={1.4}>
    <circle cx="4.2" cy="4.6" r="1.9" />
    <circle cx="12" cy="3.6" r="1.4" />
    <circle cx="11.4" cy="11.8" r="2.2" />
    <circle cx="3.4" cy="11.4" r="1.3" />
    <path d="M5.9 5.2 9.8 10M5.7 4.2l4.9-.4M4 6.5v3.6M5 11.5l4.2.2" />
  </Icon>
);

export const IconGroups = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="5" cy="5.5" r="2.2" />
    <circle cx="11" cy="5.5" r="2.2" />
    <circle cx="8" cy="11" r="2.2" />
    <path d="M1.5 8.5c0 4.2 3 6 6.5 6s6.5-1.8 6.5-6" strokeDasharray="1.6 1.6" />
  </Icon>
);

export const IconHistory = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.8 8a5.2 5.2 0 1 0 1.6-3.7L2.8 5.8" />
    <path d="M2.8 2.8v3h3M8 5.2V8l2 1.3" />
  </Icon>
);

export const IconStar = (p: IconProps) => (
  <Icon {...p}>
    <path d="m8 2 1.8 3.7 4 .6-2.9 2.8.7 4L8 11.2 4.4 13.1l.7-4-2.9-2.8 4-.6z" />
  </Icon>
);

export const IconEye = (p: IconProps) => (
  <Icon {...p}>
    <path d="M1.5 8s2.4-4.5 6.5-4.5S14.5 8 14.5 8 12.1 12.5 8 12.5 1.5 8 1.5 8Z" />
    <circle cx="8" cy="8" r="1.9" />
  </Icon>
);

export const IconEyeOff = (p: IconProps) => (
  <Icon {...p}>
    <path d="M6.2 3.8A6.6 6.6 0 0 1 8 3.5c4.1 0 6.5 4.5 6.5 4.5a11 11 0 0 1-1.7 2.2M10 11.9a5.8 5.8 0 0 1-2 .6C3.9 12.5 1.5 8 1.5 8a11.3 11.3 0 0 1 2.6-3" />
    <path d="m2 2 12 12" />
  </Icon>
);

export const IconJson = (p: IconProps) => (
  <Icon {...p}>
    <path d="M5.5 2.5c-1.5 0-2 .8-2 2v1.5c0 1-.6 2-1.5 2 .9 0 1.5 1 1.5 2v1.5c0 1.2.5 2 2 2M10.5 2.5c1.5 0 2 .8 2 2v1.5c0 1 .6 2 1.5 2-.9 0-1.5 1-1.5 2v1.5c0 1.2-.5 2-2 2" />
  </Icon>
);

export const IconFocus = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="8" cy="8" r="2.4" fill="currentColor" stroke="none" />
    <circle cx="8" cy="8" r="5.6" strokeDasharray="1.8 1.9" opacity=".55" />
  </Icon>
);

export const IconSave = (p: IconProps) => (
  <Icon {...p}>
    <path d="M3 3h8l2 2v8H3z" />
    <path d="M5.5 3v3.5h4V3M5.5 13V9.5h5V13" />
  </Icon>
);

export const IconShare = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="4" cy="8" r="1.6" />
    <circle cx="12" cy="4" r="1.6" />
    <circle cx="12" cy="12" r="1.6" />
    <path d="M5.4 7.2 10.6 4.8M5.4 8.8l5.2 2.4" />
  </Icon>
);

export const IconSnapshot = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2" y="5" width="12" height="8.5" rx="1.5" />
    <circle cx="8" cy="9.2" r="2.2" />
    <path d="M5.5 5 6.5 3h3l1 2" />
  </Icon>
);

export const IconNewCanvas = (p: IconProps) => (
  <Icon {...p}>
    <path d="M9.5 2.5H4v11h8V5z" />
    <path d="M9.5 2.5V5H12M8 7.5v3.5M6.25 9.25h3.5" />
  </Icon>
);

export const IconFolder = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2 4.5h4l1.5 1.5H14v6.5H2z" />
  </Icon>
);

export const IconPulse = (p: IconProps) => (
  <Icon {...p}>
    <path d="M1.5 8h3l1.5-4 3 8 1.5-4h4" />
  </Icon>
);

export const IconServer = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="3" width="11" height="4" rx="1" />
    <rect x="2.5" y="9" width="11" height="4" rx="1" />
    <path d="M5 5h.01M5 11h.01" />
  </Icon>
);

export const IconUsers = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="6" cy="6" r="2.2" />
    <path d="M2 13c0-2.2 1.8-3.6 4-3.6s4 1.4 4 3.6" />
    <path d="M10.5 4.2a2 2 0 0 1 0 3.6M12 9.6c1.2.5 2 1.6 2 3.4" />
  </Icon>
);

export const IconTag = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 8.5V3h5.5l6 6-5.5 5.5z" />
    <circle cx="5.5" cy="6" r=".8" />
  </Icon>
);

export const IconBuilding = (p: IconProps) => (
  <Icon {...p}>
    <rect x="3.5" y="2.5" width="9" height="11" />
    <path d="M6 5.5h1M9 5.5h1M6 8h1M9 8h1M7 13.5V11h2v2.5" />
  </Icon>
);

export const IconInbox = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2 9l1.5-5.5h9L14 9v4H2z" />
    <path d="M2 9h3.5l.5 1.5h4l.5-1.5H14" />
  </Icon>
);

export const IconSettings = (p: IconProps) => (
  <Icon {...p}>
    <path d="M3 5h10M3 11h10" />
    <circle cx="6" cy="5" r="1.6" />
    <circle cx="10" cy="11" r="1.6" />
  </Icon>
);

export const IconRows = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 4h11M2.5 8h11M2.5 12h11" />
  </Icon>
);

export const IconTimeline = (p: IconProps) => (
  <Icon {...p}>
    <path d="M3 13V8M6.5 13V3.5M10 13V6M13.5 13V9" />
  </Icon>
);

export const IconGraph = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="4" cy="4.5" r="1.6" />
    <circle cx="12" cy="6" r="1.6" />
    <circle cx="6.5" cy="12" r="1.6" />
    <path d="M5.5 5l5 .7M4.6 6l1.3 4.4M11 7.3l-3.4 3.6" />
  </Icon>
);

export const IconLanes = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 4.5h11M2.5 8h11M2.5 11.5h11M5.5 3v10M10.5 3v10" />
  </Icon>
);

export const IconPin = (p: IconProps) => (
  <Icon {...p}>
    <path d="M9.6 2.4l4 4-1.9.8-2.3 2.3.5 2.4-1.2 1.2-2.6-2.6-3.6 3.6M6.5 6.1l-2.2-.4 1.2-1.2 2.4.4z" />
  </Icon>
);

export const IconFloat = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="5.5" width="8" height="8" rx="1" />
    <path d="M5.5 5.5V3.5a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-2" />
  </Icon>
);

export const IconDockLeft = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="2.5" width="11" height="11" rx="1" />
    <path d="M6.5 2.5v11M4.2 5.5h.6M4.2 7.5h.6" />
  </Icon>
);

export const IconDockCenter = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="2.5" width="11" height="11" rx="1" />
    <rect x="5" y="5" width="6" height="6" rx="0.5" />
  </Icon>
);

export const IconDockRight = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="2.5" width="11" height="11" rx="1" />
    <path d="M9.5 2.5v11M11.2 5.5h.6M11.2 7.5h.6" />
  </Icon>
);

export const IconDockBottom = (p: IconProps) => (
  <Icon {...p}>
    <rect x="2.5" y="2.5" width="11" height="11" rx="1" />
    <path d="M2.5 9.5h11M5.5 11.5h2" />
  </Icon>
);

export const IconGrip = (p: IconProps) => (
  <Icon {...p}>
    <path d="M13 8.5 8.5 13M13 11.5 11.5 13" />
  </Icon>
);

export const IconPinFilled = (p: IconProps) => (
  <Icon {...p}>
    <path d="M9.6 2.4l4 4-1.9.8-2.3 2.3.5 2.4-1.2 1.2-2.6-2.6-3.6 3.6M6.5 6.1l-2.2-.4 1.2-1.2 2.4.4z" fill="currentColor" />
  </Icon>
);

export const IconExternal = (p: IconProps) => (
  <Icon {...p}>
    <path d="M9 2.5h4.5V7" />
    <path d="M13.5 2.5 7.5 8.5" />
    <path d="M11.5 9.5V13h-8V5h3.5" />
  </Icon>
);

export const IconArkham = (p: IconProps) => (
  <Icon {...p}>
    <path d="M8 2.5 13 13" />
    <path d="M8 2.5 3 13" />
    <path d="M5.2 9.5h5.6" />
  </Icon>
);

export const IconImport = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2.5 11.5V13h11v-1.5" />
    <path d="M3 8.5h2l1.5-3 2 5 1.5-3.5h3" />
  </Icon>
);

export const IconHighlight = (p: IconProps) => (
  <Icon {...p}>
    <path d="M2 5.5V3.2A1.2 1.2 0 0 1 3.2 2h2.3M10.5 2h2.3A1.2 1.2 0 0 1 14 3.2v2.3M14 10.5v2.3a1.2 1.2 0 0 1-1.2 1.2h-2.3M5.5 14H3.2A1.2 1.2 0 0 1 2 12.8v-2.3" />
    <circle cx="8" cy="8" r="1.7" fill="currentColor" stroke="none" />
  </Icon>
);

export const IconOutline = (p: IconProps) => (
  <Icon {...p}>
    <rect x="1.8" y="1.8" width="12.4" height="12.4" rx="3.4" strokeDasharray="2 1.6" />
    <circle cx="6" cy="6.2" r="1.2" />
    <circle cx="10.2" cy="9.8" r="1.2" />
  </Icon>
);

export const IconLock = (p: IconProps) => (
  <Icon {...p}>
    <rect x="3" y="7" width="10" height="7" rx="1.6" />
    <path d="M5.2 7V5.2a2.8 2.8 0 0 1 5.6 0V7" />
  </Icon>
);

export const IconSameValue = (p: IconProps) => (
  <Icon {...p}>
    <circle cx="5" cy="8" r="3.2" />
    <circle cx="11" cy="8" r="3.2" />
    <path d="M7.4 6.2h1.2M7.4 9.8h1.2" />
  </Icon>
);
