import type { GraphResponse, GraphRoot, GraphScope } from '../api/types';
import type { Annotation } from '../graph/annotations';
import type { LabelMode } from '../graph/draw';
import { DEFAULT_FILTERS, type GraphFilters, type NodePosition } from '../graph/model';
import type { BlockSpan } from './blockRange';
import { parseFloor } from './fiat';
import { MAX_STOPS } from './trail';
import { parseGroups, type GraphGroup } from './groups';

export const CANVAS_KIND = 'ledgerscope.canvas';
export const CANVAS_VERSION = 1;

export interface SavedPosition {
  x: number;
  y: number;
  pinned?: boolean;
}

export interface CanvasDocument {
  kind: typeof CANVAS_KIND;
  version: typeof CANVAS_VERSION;
  chain_id: number;
  all_networks?: boolean;
  scope: GraphScope;
  roots: GraphRoot[];
  selection: BlockSpan;
  ranges: BlockSpan[];
  filters: GraphFilters;
  label_mode: LabelMode;
  show_flow: boolean;
  removed: string[];
  hidden_txs: string[];
  groups: GraphGroup[];
  dimmed: string[];
  path: string[];
  annotations: Annotation[];
  positions: Record<string, SavedPosition>;
  graph: GraphResponse | null;
  trace: GraphResponse | null;
}

export interface CanvasState {
  chainId: number;
  allNetworks: boolean;
  scope: GraphScope;
  roots: GraphRoot[];
  selection: BlockSpan;
  ranges: BlockSpan[];
  filters: GraphFilters;
  labelMode: LabelMode;
  showFlow: boolean;
  removed: Set<string>;
  hiddenTxs: Set<string>;
  groups: GraphGroup[];
  dimmed: Set<string>;
  path: string[];
  annotations: Annotation[];
  positions: Map<string, NodePosition>;
  graph: GraphResponse | null;
  trace: GraphResponse | null;
}

function round(value: number): number {
  return Math.round(value * 10) / 10;
}

export function toDocument(state: CanvasState, withGraph = true): CanvasDocument {
  const positions: Record<string, SavedPosition> = {};
  for (const [id, position] of state.positions) {
    if (!Number.isFinite(position.x) || !Number.isFinite(position.y)) continue;
    const pinned = position.fx !== null && position.fx !== undefined;
    positions[id] = pinned ? { x: round(position.x), y: round(position.y), pinned } : { x: round(position.x), y: round(position.y) };
  }

  return {
    kind: CANVAS_KIND,
    version: CANVAS_VERSION,
    chain_id: state.chainId,
    all_networks: state.allNetworks,
    scope: state.scope,
    roots: state.roots,
    selection: state.selection,
    ranges: state.ranges,
    filters: state.filters,
    label_mode: state.labelMode,
    show_flow: state.showFlow,
    removed: [...state.removed],
    hidden_txs: [...state.hiddenTxs],
    groups: state.groups,
    dimmed: [...state.dimmed],
    path: state.path,
    annotations: state.annotations,
    positions,
    graph: withGraph ? state.graph : null,
    trace: state.trace,
  };
}

export function fingerprint(state: CanvasState): string {
  return JSON.stringify({
    chain: state.chainId,
    scope: state.scope,
    roots: state.roots,
    selection: state.selection,
    ranges: state.ranges,
    filters: state.filters,
    label: state.labelMode,
    flow: state.showFlow,
    removed: [...state.removed].sort(),
    hiddenTxs: [...state.hiddenTxs].sort(),
    groups: state.groups,
    dimmed: [...state.dimmed].sort(),
    path: state.path,
    all: state.allNetworks,
    annotations: state.annotations,
    trace: state.trace
      ? [state.trace.nodes.length, state.trace.edges.length, state.trace.taint?.flows.length, state.trace.taint?.seeds, state.trace.taint?.direction]
      : null,
  });
}

const ANNOTATION_KINDS = new Set(['text', 'arrow', 'line', 'rectangle', 'diamond', 'ellipse', 'pencil']);
const FILL_STYLES = new Set(['none', 'solid', 'hachure', 'cross']);
const STROKE_STYLES = new Set(['solid', 'dashed', 'dotted']);
const FONTS = new Set(['hand', 'script', 'clean', 'code']);
const MAX_ANNOTATIONS = 2000;
const MAX_POINTS = 5000;

function finite(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

function optionalNumber(value: unknown, min: number, max: number): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(Math.max(value, min), max) : undefined;
}

function optionalText(value: unknown, max: number): string | undefined {
  return typeof value === 'string' ? value.slice(0, max) : undefined;
}

function parseBind(raw: unknown): { node: string; x: number; y: number } | undefined {
  if (!isObject(raw) || typeof raw.node !== 'string' || raw.node.length > 200) return undefined;
  if (!Number.isFinite(raw.x) || !Number.isFinite(raw.y)) return undefined;
  return { node: raw.node, x: Number(raw.x), y: Number(raw.y) };
}

function parseAnnotations(raw: unknown): Annotation[] {
  if (!Array.isArray(raw)) return [];
  const out: Annotation[] = [];
  for (const item of raw.slice(0, MAX_ANNOTATIONS)) {
    if (!isObject(item) || typeof item.id !== 'string' || typeof item.kind !== 'string' || !ANNOTATION_KINDS.has(item.kind)) continue;
    const points = Array.isArray(item.points)
      ? item.points
          .slice(0, MAX_POINTS)
          .filter((point): point is { x: number; y: number } => isObject(point) && Number.isFinite(point.x) && Number.isFinite(point.y))
          .map((point) => ({ x: point.x, y: point.y }))
      : undefined;
    out.push({
      id: item.id,
      kind: item.kind as Annotation['kind'],
      x: finite(item.x, 0),
      y: finite(item.y, 0),
      x2: finite(item.x2, finite(item.x, 0)),
      y2: finite(item.y2, finite(item.y, 0)),
      points,
      text: optionalText(item.text, 4000),
      color: optionalText(item.color, 32),
      strokeWidth: optionalNumber(item.strokeWidth, 0.5, 20),
      fontSize: optionalNumber(item.fontSize, 6, 200),
      fill: optionalText(item.fill, 32),
      fillStyle: typeof item.fillStyle === 'string' && FILL_STYLES.has(item.fillStyle) ? (item.fillStyle as Annotation['fillStyle']) : undefined,
      strokeStyle: typeof item.strokeStyle === 'string' && STROKE_STYLES.has(item.strokeStyle) ? (item.strokeStyle as Annotation['strokeStyle']) : undefined,
      roughness: optionalNumber(item.roughness, 0, 4),
      opacity: optionalNumber(item.opacity, 0.05, 1),
      font: typeof item.font === 'string' && FONTS.has(item.font) ? (item.font as Annotation['font']) : undefined,
      seed: optionalNumber(item.seed, 0, 2 ** 31),
      anchor: parseBind(item.anchor),
      from: parseBind(item.from),
      to: parseBind(item.to),
    });
  }
  return out;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isRoot(value: unknown): value is GraphRoot {
  return isObject(value) && typeof value.address === 'string' && typeof value.depth === 'number';
}

function isSpan(value: unknown): value is BlockSpan {
  return isObject(value) && Number.isFinite(value.from) && Number.isFinite(value.to);
}

function isGraph(value: unknown): value is GraphResponse {
  return isObject(value) && Array.isArray(value.nodes) && Array.isArray(value.edges);
}

export function parseDocument(raw: unknown): CanvasDocument {
  if (!isObject(raw) || raw.kind !== CANVAS_KIND) {
    throw new Error('This canvas was not saved by Ledgerscope.');
  }
  if (raw.version !== CANVAS_VERSION) {
    throw new Error(`This canvas has format version ${String(raw.version)}, this build reads ${CANVAS_VERSION}.`);
  }
  if (!Number.isFinite(raw.chain_id) || !Array.isArray(raw.roots) || !raw.roots.every(isRoot) || !isSpan(raw.selection)) {
    throw new Error('This canvas is damaged: chain, roots or block range are missing.');
  }

  const positions: Record<string, SavedPosition> = {};
  if (isObject(raw.positions)) {
    for (const [id, position] of Object.entries(raw.positions)) {
      if (isObject(position) && Number.isFinite(position.x) && Number.isFinite(position.y)) {
        positions[id] = { x: Number(position.x), y: Number(position.y), pinned: position.pinned === true };
      }
    }
  }

  return {
    kind: CANVAS_KIND,
    version: CANVAS_VERSION,
    chain_id: Number(raw.chain_id),
    all_networks: typeof raw.all_networks === 'boolean' ? raw.all_networks : undefined,
    scope: raw.scope === 'blocks' || raw.scope === 'taint' ? raw.scope : 'roots',
    roots: raw.roots,
    selection: raw.selection,
    ranges: Array.isArray(raw.ranges) && raw.ranges.length > 0 && raw.ranges.every(isSpan) ? raw.ranges : [raw.selection],
    filters: isObject(raw.filters) ? { ...DEFAULT_FILTERS, ...(raw.filters as Partial<GraphFilters>), minFiat: parseFloor(raw.filters.minFiat) } : DEFAULT_FILTERS,
    label_mode: (typeof raw.label_mode === 'string' ? raw.label_mode : 'auto') as LabelMode,
    show_flow: raw.show_flow !== false,
    removed: Array.isArray(raw.removed) ? raw.removed.filter((id): id is string => typeof id === 'string') : [],
    hidden_txs: Array.isArray(raw.hidden_txs) ? raw.hidden_txs.filter((hash): hash is string => typeof hash === 'string') : [],
    groups: parseGroups(raw.groups),
    dimmed: Array.isArray(raw.dimmed) ? raw.dimmed.filter((id): id is string => typeof id === 'string') : [],
    path: Array.isArray(raw.path) ? raw.path.filter((id): id is string => typeof id === 'string' && id.length <= 64).slice(0, MAX_STOPS) : [],
    annotations: parseAnnotations(raw.annotations),
    positions,
    graph: isGraph(raw.graph) ? raw.graph : null,
    trace: isGraph(raw.trace) ? raw.trace : null,
  };
}

export function restoredPositions(document: CanvasDocument): Map<string, NodePosition> {
  const out = new Map<string, NodePosition>();
  for (const [id, position] of Object.entries(document.positions)) {
    out.set(id, {
      x: position.x,
      y: position.y,
      vx: 0,
      vy: 0,
      fx: position.pinned ? position.x : null,
      fy: position.pinned ? position.y : null,
    });
  }
  return out;
}

export function documentBytes(document: CanvasDocument): number {
  return new Blob([JSON.stringify(document)]).size;
}
