import React, { SVGProps } from "react";

/**
 * Original icon set for Upscayl.
 *
 * These are hand-written SVGs created specifically for this fork. They replace
 * every icon that was previously pulled from "lucide-react" so the app does not
 * ship third-party icon artwork. Each component keeps the same export name and
 * accepts standard SVG props (className, size, ...), so existing call sites only
 * need their import path changed.
 */

type IconProps = SVGProps<SVGSVGElement>;

const base = {
  xmlns: "http://www.w3.org/2000/svg",
  viewBox: "0 0 24 24",
  width: 24,
  height: 24,
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 2,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
};

export const ChevronLeftIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M15 5l-7 7 7 7" />
  </svg>
);

export const ChevronRightIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M9 5l7 7-7 7" />
  </svg>
);

export const EllipsisIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="5" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="19" cy="12" r="1.4" fill="currentColor" stroke="none" />
  </svg>
);

export const WrenchIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M14.7 6.3a4 4 0 105.4 5.4l-2.2-2.2-2 2-1.2-1.2 2-2-2-2z" />
    <path d="M14.7 11.7L4.5 21.9a2 2 0 01-2.8-2.8l10.2-10.2" />
  </svg>
);

export const X = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);

export const Settings = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="12" cy="12" r="3" />
    <path d="M12 2v3M12 19v3M4.2 4.2l2.1 2.1M17.7 17.7l2.1 2.1M2 12h3M19 12h3M4.2 19.8l2.1-2.1M17.7 6.3l2.1-2.1" />
  </svg>
);

export const Search = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="11" cy="11" r="7" />
    <path d="M20 20l-4.2-4.2" />
  </svg>
);

export const GripVertical = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="9" cy="6" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="15" cy="6" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="9" cy="12" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="15" cy="12" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="9" cy="18" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="15" cy="18" r="1.2" fill="currentColor" stroke="none" />
  </svg>
);

export const SkullIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M12 3a7 7 0 00-7 7c0 2.4 1.2 4.2 2.8 5.3V18h8.4v-2.7C17.8 14.2 19 12.4 19 10a7 7 0 00-7-7z" />
    <circle cx="9" cy="10" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="15" cy="10" r="1.4" fill="currentColor" stroke="none" />
    <path d="M10 21h4M11 18v3M13 18v3" />
  </svg>
);

export const Maximize2 = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" />
  </svg>
);

export const SwatchBookIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="3" y="4" width="7" height="16" rx="2" />
    <rect x="12" y="4" width="4" height="16" rx="2" />
    <rect x="18" y="4" width="3" height="16" rx="1.5" />
    <path d="M6.5 8h.01M14 8h.01M19.5 8h.01" />
  </svg>
);

export const ImageIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <circle cx="8.5" cy="9.5" r="1.5" />
    <path d="M21 15l-4.5-4.5L7 20" />
  </svg>
);

export const VideoIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="2.5" y="5" width="14" height="14" rx="2.5" />
    <path d="M16.5 10l5-3v10l-5-3z" />
  </svg>
);

export const LayersIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M12 3L3 8l9 5 9-5-9-5z" />
    <path d="M3 13l9 5 9-5" />
    <path d="M3 17.5l9 4.5 9-4.5" />
  </svg>
);

export const ColumnsIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M12 4v16" />
  </svg>
);

export const CropIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M6 2v14a2 2 0 002 2h14" />
    <path d="M18 22V8a2 2 0 00-2-2H2" />
  </svg>
);

export const FolderIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2V7z" />
  </svg>
);

export const SparklesIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8L12 3z" />
    <path d="M19 3v3M17.5 4.5h3" />
    <path d="M5 17v3M3.5 18.5h3" />
  </svg>
);

export const PackageIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M12 2.5L3.5 7v10L12 21.5l8.5-4.5V7L12 2.5z" />
    <path d="M3.5 7L12 11.5 20.5 7M12 11.5V21.5" />
  </svg>
);

export const QueueListIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M4 6h16M4 12h11M4 18h8" />
    <path d="M18 14v6M15 17h6" />
  </svg>
);

export const SlidersIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M4 6h16M4 12h16M4 18h16" />
    <circle cx="9" cy="6" r="2" fill="currentColor" />
    <circle cx="15" cy="12" r="2" fill="currentColor" />
    <circle cx="11" cy="18" r="2" fill="currentColor" />
  </svg>
);

export const PanelLeftIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M9 4v16" />
  </svg>
);

export const FlaskIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M9 3h6M10 3v5.5L4.8 18a2 2 0 001.7 3h11a2 2 0 001.7-3L14 8.5V3" />
    <path d="M7.5 15h9" />
  </svg>
);

export const RefreshIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M20 11a8 8 0 10-2.3 5.7" />
    <path d="M20 4v7h-7" />
  </svg>
);

export const ZoomInIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="11" cy="11" r="7" />
    <path d="M20 20l-4.2-4.2M11 8v6M8 11h6" />
  </svg>
);

export const ZoomOutIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="11" cy="11" r="7" />
    <path d="M20 20l-4.2-4.2M8 11h6" />
  </svg>
);

export const EyeIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6z" />
    <circle cx="12" cy="12" r="3" />
  </svg>
);

export const UploadCloudIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M12 16V8m0 0l-3.5 3.5M12 8l3.5 3.5" />
    <path d="M20 16.5A4.5 4.5 0 0017.5 8h-.7A6 6 0 005.2 9.8 4 4 0 004 17.5h3" />
  </svg>
);

export const BarChartIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M6 20v-6M12 20V10M18 20V4" />
  </svg>
);

export const BlendIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <circle cx="9.5" cy="12" r="5.5" />
    <circle cx="14.5" cy="12" r="5.5" />
  </svg>
);

export const StopSquareIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <rect x="6" y="6" width="12" height="12" rx="2" fill="currentColor" stroke="none" />
  </svg>
);

export const ArrowRightIcon = (props: IconProps) => (
  <svg {...base} {...props}>
    <path d="M5 12h14M13 6l6 6-6 6" />
  </svg>
);

export default {
  ChevronLeftIcon,
  ChevronRightIcon,
  EllipsisIcon,
  WrenchIcon,
  X,
  Settings,
  Search,
  GripVertical,
  SkullIcon,
  Maximize2,
  SwatchBookIcon,
  ImageIcon,
  VideoIcon,
  LayersIcon,
  ColumnsIcon,
  CropIcon,
  FolderIcon,
  SparklesIcon,
  PackageIcon,
  QueueListIcon,
  SlidersIcon,
  PanelLeftIcon,
  FlaskIcon,
  RefreshIcon,
  ZoomInIcon,
  ZoomOutIcon,
  EyeIcon,
  UploadCloudIcon,
  BarChartIcon,
  BlendIcon,
  StopSquareIcon,
  ArrowRightIcon,
};
