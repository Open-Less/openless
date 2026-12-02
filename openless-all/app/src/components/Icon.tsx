// Shared interface icons use one 24px grid and a consistent rounded stroke.
import type { CSSProperties } from 'react';
import {
  Archive,
  ArrowRight,
  ChartNoAxesColumn,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  CircleHelp,
  Clock3,
  Cloud,
  CodeXml,
  Command,
  Copy,
  CornerDownLeft,
  Download,
  Ellipsis,
  ExternalLink,
  Eye,
  EyeOff,
  Feather,
  FileText,
  FlaskConical,
  Hash,
  History,
  Image as ImageIcon,
  Info,
  Keyboard,
  Languages,
  Link,
  ListFilter,
  Mail,
  Maximize2,
  MessageSquareText,
  Mic,
  Minimize2,
  Minus,
  Monitor,
  Option,
  PanelLeft,
  PanelsTopLeft,
  Paperclip,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Square,
  Tag,
  Trash2,
  Upload,
  UserRound,
  X,
  Zap,
  BookOpenText,
  type LucideIcon,
} from 'lucide-react';

export const ICONS: Record<string, LucideIcon> = {
  overview: ChartNoAxesColumn,
  history: History,
  vocab: BookOpenText,
  style: SlidersHorizontal,
  translate: Languages,
  selectionAsk: MessageSquareText,
  settings: Settings,
  keyboard: Keyboard,
  help: CircleHelp,
  alert: CircleAlert,
  paperclip: Paperclip,
  mic: Mic,
  text: FileText,
  search: Search,
  plus: Plus,
  check: Check,
  x: X,
  copy: Copy,
  eye: Eye,
  eyeOff: EyeOff,
  trash: Trash2,
  refresh: RefreshCw,
  sparkle: Sparkles,
  flask: FlaskConical,
  bolt: Zap,
  clock: Clock3,
  hash: Hash,
  chevDown: ChevronDown,
  chevRight: ChevronRight,
  chevLeft: ChevronLeft,
  chevLR: CodeXml,
  collapse: Minimize2,
  expand: Maximize2,
  layout: PanelLeft,
  cmd: Command,
  option: Option,
  esc: CornerDownLeft,
  enter: CornerDownLeft,
  inserted: Check,
  cloud: Cloud,
  mac: Monitor,
  win: PanelsTopLeft,
  doc: FileText,
  image: ImageIcon,
  link: Link,
  filter: ListFilter,
  archive: Archive,
  arrowRight: ArrowRight,
  tag: Tag,
  user: UserRound,
  mail: Mail,
  info: Info,
  shield: ShieldCheck,
  external: ExternalLink,
  close: X,
  more: Ellipsis,
  play: Play,
  download: Download,
  upload: Upload,
  pencil: Pencil,
  feather: Feather,
  minimize: Minus,
  maximize: Square,
  restore: Copy,
};

export interface IconProps {
  name: string;
  size?: number;
  stroke?: string;
  strokeWidth?: number;
  fill?: string;
  style?: CSSProperties;
  className?: string;
}

export function Icon({
  name,
  size = 16,
  stroke = 'currentColor',
  strokeWidth = 1.75,
  fill = 'none',
  style,
  className,
}: IconProps) {
  const Glyph = ICONS[name];
  if (!Glyph) return null;
  return (
    <Glyph
      size={size}
      stroke={stroke}
      strokeWidth={strokeWidth}
      fill={fill}
      style={{ flexShrink: 0, ...style }}
      className={className}
      aria-hidden="true"
      focusable="false"
    />
  );
}
