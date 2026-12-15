export type AnnotationTool = 'select' | 'text' | 'arrow' | 'line' | 'rectangle' | 'diamond' | 'ellipse' | 'pencil';
export type AnnotationKind = Exclude<AnnotationTool, 'select'>;

export type FillStyle = 'none' | 'solid' | 'hachure' | 'cross';
export type StrokeStyle = 'solid' | 'dashed' | 'dotted';
export type AnnotationFont = 'hand' | 'script' | 'clean' | 'code';

export interface NodeBind {
  node: string;
  x: number;
  y: number;
}

export interface Annotation {
  id: string;
  kind: AnnotationKind;
  x: number;
  y: number;
  x2: number;
  y2: number;
  points?: Array<{ x: number; y: number }>;
  text?: string;
  color?: string;
  strokeWidth?: number;
  fontSize?: number;
  fill?: string;
  fillStyle?: FillStyle;
  strokeStyle?: StrokeStyle;
  roughness?: number;
  opacity?: number;
  font?: AnnotationFont;
  seed?: number;
  anchor?: NodeBind;
  from?: NodeBind;
  to?: NodeBind;
}

export interface AnnotationStyle {
  color: string;
  strokeWidth: number;
  fontSize: number;
  fill: string;
  fillStyle: FillStyle;
  strokeStyle: StrokeStyle;
  roughness: number;
  opacity: number;
  font: AnnotationFont;
}

export const DEFAULT_ANNOTATION_STYLE: AnnotationStyle = {
  color: '#4f8cff',
  strokeWidth: 2,
  fontSize: 20,
  fill: '#4f8cff',
  fillStyle: 'none',
  strokeStyle: 'solid',
  roughness: 1,
  opacity: 1,
  font: 'hand',
};

export const FONT_FAMILIES: Record<AnnotationFont, { label: string; css: string; weight: number; lineHeight: number }> = {
  hand: { label: 'Hand', css: '"Neucha", "Caveat", "Comic Sans MS", cursive', weight: 400, lineHeight: 1.3 },
  script: { label: 'Script', css: '"Caveat", "Neucha", cursive', weight: 500, lineHeight: 1.15 },
  clean: { label: 'Clean', css: '"Inter", system-ui, sans-serif', weight: 500, lineHeight: 1.3 },
  code: { label: 'Code', css: '"JetBrains Mono", ui-monospace, monospace', weight: 500, lineHeight: 1.35 },
};

export function fontOf(item: { font?: AnnotationFont }) {
  return FONT_FAMILIES[item.font ?? 'clean'] ?? FONT_FAMILIES.clean;
}

export function newSeed(): number {
  return Math.floor(Math.random() * 2 ** 31);
}

export interface ClusterOverlay {
  kind: 'cluster';
  id: string;
  nodeIds: string[];
  label?: string;
}

export type WorldOverlay = { kind: 'annotation'; annotation: Annotation } | ClusterOverlay;
