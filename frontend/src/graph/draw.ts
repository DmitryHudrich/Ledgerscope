import type { GraphEdge } from '../api/types';
import { locale, t as translated } from '../i18n';
import { withAlpha, type VizPalette } from '../lib/theme';
import { isQuiet, type GraphLink, type GraphModel, type GraphNode } from './model';
import { slotKey, TX_STEP, type TimeScale, type TimeSlot } from './timeScale';
import { addressName } from '../lib/labelDisplay';
import { docksOf } from './dock';
import { legLabels, type LegLabel } from '../lib/swapNodes';
import type { Networks } from './networks';

export interface Transform {
  x: number;
  y: number;
  k: number;
}

export type LabelMode = 'auto' | 'all' | 'none';

export interface Scene {
  model: GraphModel;
  palette: VizPalette;
  transform: Transform;

  width: number;
  height: number;

  dpr: number;
  activeId: string | null;
  selectedId: string | null;
  selectedIds?: Set<string>;
  selectedLinkIds?: Set<string> | null;
  marked?: { nodes: Set<string>; links: Set<string> } | null;
  litGroups?: ReadonlySet<string> | null;
  nodeColors?: ReadonlyMap<string, readonly string[]> | null;
  nodeLabels?: Map<string, string>;
  highlightNodes: Set<string> | null;
  highlightLinks: Set<string> | null;
  searchMatches: Set<string>;
  deanon?: Map<string, number>;
  bridges?: ReadonlyMap<string, unknown> | null;
  bridgeLinks?: ReadonlyMap<string, unknown> | null;

  focusMix: number;
  labelMode: LabelMode;

  time: number;
  showGrid: boolean;
  showFlow: boolean;
  transparentBackground?: boolean;
  groups?: SceneGroup[];
  networks?: Networks | null;
  fade?: SceneFade | null;
  showTransfers?: boolean;
  entityLinks?: SceneEntityLink[];
  timeAxis?: TimeScale | null;
  blockStripes?: boolean;
  blockNumbers?: boolean;
  blockFull?: boolean;
}

export interface SceneEntityLink {
  id: string;
  source: GraphNode;
  target: GraphNode;
  lines: string[];
  relation: boolean;
  lit?: boolean;
}

export interface SceneFade {
  nodes: Set<string>;
  links: Set<string>;
  opacity: number;
  blur: number;
}

let fadeLayer: HTMLCanvasElement | null = null;

function layerFor(width: number, height: number): CanvasRenderingContext2D | null {
  if (typeof document === 'undefined') return null;
  fadeLayer ??= document.createElement('canvas');
  if (fadeLayer.width !== width) fadeLayer.width = width;
  if (fadeLayer.height !== height) fadeLayer.height = height;
  return fadeLayer.getContext('2d');
}

export interface SceneGroup {
  id: string;
  name: string;
  color: string;
  nodes: GraphNode[];
  links: GraphLink[];
  split?: boolean;
}

export const DIM = 0.86;
export const MARK_COLOR = '#3fd17a';
const MAX_LABELS = 90;
const FONT = 'system-ui, -apple-system, "Segoe UI", sans-serif';

export function nodeColor(node: GraphNode, palette: VizPalette): string {
  if (node.kind === 'contract') return palette.contract;
  if (node.kind === 'swap') return palette.swap;
  return palette.eoa;
}

export function linkColor(link: GraphLink, palette: VizPalette, lit: boolean): string {
  if (link.taint > 0) return palette.taint;
  if (link.tone === 'swap') return palette.swap;
  if (link.tone === 'token' || link.tone === 'mixed') return palette.token;
  if (link.tone === 'approval') return palette.approval;
  if (link.tone === 'deployment') return palette.contract;
  if (isQuiet(link.tone)) return palette.edge;
  return lit ? nodeColor(link.source, palette) : palette.edge;
}

export function toWorld(t: Transform, sx: number, sy: number): { x: number; y: number } {
  return { x: (sx - t.x) / t.k, y: (sy - t.y) / t.k };
}

export function toScreen(t: Transform, wx: number, wy: number): { x: number; y: number } {
  return { x: wx * t.k + t.x, y: wy * t.k + t.y };
}

function controlPoint(link: GraphLink): { cx: number; cy: number } {
  const { source, target } = link;
  const mx = (source.x + target.x) / 2;
  const my = (source.y + target.y) / 2;
  if (!link.curve) return { cx: mx, cy: my };
  const dx = target.x - source.x;
  const dy = target.y - source.y;
  return { cx: mx - dy * link.curve, cy: my + dx * link.curve };
}

export function pointOnLink(link: GraphLink, t: number): { x: number; y: number } {
  const { cx, cy } = controlPoint(link);
  const u = 1 - t;
  return {
    x: u * u * link.source.x + 2 * u * t * cx + t * t * link.target.x,
    y: u * u * link.source.y + 2 * u * t * cy + t * t * link.target.y,
  };
}

interface Column {
  x: Map<GraphEdge, number>;
  links: Map<GraphLink, { min: number; max: number }>;
  nodes: Map<GraphNode, { min: number; max: number }>;
}

const columns = new WeakMap<GraphModel, { axis: TimeScale; links: number; column: Column }>();

function timelineColumn(model: GraphModel, axis: TimeScale): Column {
  const known = columns.get(model);
  if (known && known.axis === axis && known.links === model.links.length) return known.column;

  const bySlot = new Map<TimeSlot, GraphEdge[]>();
  for (const link of model.links) {
    for (const edge of link.txs) {
      if (!edge.timestamp) continue;
      const slot = axis.slotOf(slotKey(edge.block_number, edge.timestamp));
      if (!slot) continue;
      const list = bySlot.get(slot);
      if (list) list.push(edge);
      else bySlot.set(slot, [edge]);
    }
  }
  const x = new Map<GraphEdge, number>();
  for (const [slot, edges] of bySlot) {
    edges.sort((p, q) => (p.tx_hash < q.tx_hash ? -1 : p.tx_hash > q.tx_hash ? 1 : 0));
    edges.forEach((edge, position) => x.set(edge, slot.x + (position - (edges.length - 1) / 2) * TX_STEP));
  }

  const links = new Map<GraphLink, { min: number; max: number }>();
  const nodes = new Map<GraphNode, { min: number; max: number }>();
  const widen = (node: GraphNode, value: number) => {
    const span = nodes.get(node);
    if (span) {
      if (value < span.min) span.min = value;
      if (value > span.max) span.max = value;
    } else {
      nodes.set(node, { min: Math.min(node.x, value), max: Math.max(node.x, value) });
    }
  };
  for (const node of model.nodes) nodes.set(node, { min: node.x, max: node.x });
  for (const link of model.links) {
    let min = Math.min(link.source.x, link.target.x);
    let max = Math.max(link.source.x, link.target.x);
    for (const edge of link.txs) {
      const value = x.get(edge);
      if (value === undefined) continue;
      if (value < min) min = value;
      if (value > max) max = value;
      widen(link.source, value);
      widen(link.target, value);
    }
    links.set(link, { min, max });
  }

  const column = { x, links, nodes };
  columns.set(model, { axis, links: model.links.length, column });
  return column;
}

function txColumn(column: Column, link: GraphLink, edge: GraphEdge): number {
  return column.x.get(edge) ?? Math.max(link.source.x, link.target.x);
}

const BAND_H = 10;
const BAND_MIN = 14;

interface LaneTag {
  band?: boolean;
  node: GraphNode;
  x: number;
  y: number;
  w: number;
  h: number;
}

const laneTags = new WeakMap<GraphModel, LaneTag[]>();

function drawBlockStripes(ctx: CanvasRenderingContext2D, scene: Scene, axis: TimeScale, view: { minX: number; minY: number; maxX: number; maxY: number }): void {
  const { palette, transform: t } = scene;
  ctx.save();
  ctx.fillStyle = withAlpha(palette.inkMuted, 0.12);
  axis.slots.forEach((slot, index) => {
    if (index % 2 === 1) return;
    if (slot.right < view.minX || slot.left > view.maxX) return;
    if ((slot.right - slot.left) * t.k < 2) return;
    ctx.fillRect(slot.left, view.minY, slot.right - slot.left, view.maxY - view.minY);
  });
  ctx.restore();
}

const blockTails = new WeakMap<TimeScale, number>();

function blockPrefix(axis: TimeScale): number {
  const known = blockTails.get(axis);
  if (known !== undefined) return known;
  const digits = axis.slots.filter((slot) => slot.block > 0).map((slot) => String(slot.block));
  let cut = 0;
  if (digits.length > 1) {
    const first = digits[0];
    const limit = Math.min(...digits.map((value) => value.length)) - 2;
    while (cut < limit && digits.every((value) => value[cut] === first[cut])) cut += 1;
  }
  blockTails.set(axis, cut);
  return cut;
}

function drawBlockNumbers(ctx: CanvasRenderingContext2D, scene: Scene, axis: TimeScale): void {
  const { transform: t, palette, width, height, dpr } = scene;
  const cut = scene.blockFull ? 0 : blockPrefix(axis);
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillStyle = withAlpha(palette.ink, 0.1);
  for (const slot of axis.slots) {
    if (slot.block <= 0) continue;
    const sx = slot.x * t.k + t.x;
    const room = (slot.right - slot.left) * t.k;
    if (sx + room / 2 < 0 || sx - room / 2 > width) continue;
    const text = cut > 0 ? String(slot.block).slice(cut) : slot.block.toLocaleString(locale());
    const size = Math.min(48, (room - 8) / (text.length * 0.62));
    if (size < 9) continue;
    ctx.font = `700 ${size}px ${FONT}`;
    ctx.fillText(text, sx, height / 2);
  }
  ctx.restore();
}

function drawLanes(ctx: CanvasRenderingContext2D, nodes: GraphNode[], scene: Scene, axis: TimeScale, alpha: number, tags: LaneTag[]): void {
  if (nodes.length === 0) return;
  const { transform: t, palette, model } = scene;
  const column = timelineColumn(model, axis);
  const fontPx = 11;
  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.lineWidth = 1 / t.k;
  ctx.font = `500 ${fontPx / t.k}px ${FONT}`;
  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  for (const node of nodes) {
    const span = column.nodes.get(node);
    if (!span) continue;
    const chosen = node.id === scene.selectedId || scene.selectedIds?.has(node.id) === true;
    const matched = chosen || scene.searchMatches.has(node.id) || scene.highlightNodes?.has(node.id) === true;
    const left = Math.min(span.min, span.max - BAND_MIN);
    const right = Math.max(span.max, span.min + BAND_MIN);
    const active = node.id === scene.activeId;
    const colors = colorsOf(node, scene);
    const base = colors[0];
    ctx.beginPath();
    ctx.roundRect(left - BAND_H / 2, node.y - BAND_H / 2, right - left + BAND_H, BAND_H, BAND_H / 2);
    ctx.fillStyle = colors.length > 1 ? split(ctx.createLinearGradient(0, node.y - BAND_H / 2, 0, node.y + BAND_H / 2), colors, 1) : base;
    ctx.fill();
    ctx.strokeStyle = chosen ? palette.ink : active ? palette.inkSecondary : withAlpha(palette.surface, 0.9);
    ctx.lineWidth = (chosen || active ? 1.6 : 1) / t.k;
    ctx.stroke();
    tags.push({ node, x: left - BAND_H / 2, y: node.y - BAND_H / 2, w: right - left + BAND_H, h: BAND_H, band: true });
    if (scene.labelMode === 'none' && !matched) continue;
    if (t.k < 0.4 && !matched) continue;
    const text = scene.nodeLabels?.get(node.id) ?? addressName(node.id, 6, 4);
    const x = span.min - 8 / t.k;
    const w = ctx.measureText(text).width;
    ctx.strokeStyle = withAlpha(palette.plane, 0.9);
    ctx.lineWidth = 3 / t.k;
    ctx.strokeText(text, x, node.y);
    ctx.lineWidth = 1 / t.k;
    ctx.fillStyle = chosen ? palette.ink : palette.inkSecondary;
    ctx.fillText(text, x, node.y);
    tags.push({ node, x: x - w, y: node.y - fontPx / 2 / t.k, w: w + 10 / t.k, h: fontPx / t.k });
    ctx.lineWidth = 1 / t.k;
  }
  ctx.restore();
}

function loopGeometry(node: GraphNode): { cx: number; cy: number; r: number } {
  const r = node.r * 0.95 + 7;
  return { cx: node.x, cy: node.y - node.r - r * 0.55, r };
}

export function drawScene(ctx: CanvasRenderingContext2D, scene: Scene): void {
  const { transform: t, palette, model, width, height, dpr } = scene;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  if (scene.transparentBackground) {
    ctx.clearRect(0, 0, width, height);
  } else {
    ctx.fillStyle = palette.plane;
    ctx.fillRect(0, 0, width, height);
    if (scene.showGrid) drawGrid(ctx, scene);
  }

  ctx.save();
  ctx.setTransform(dpr * t.k, 0, 0, dpr * t.k, dpr * t.x, dpr * t.y);
  ctx.lineCap = 'round';

  const pad = 80 / t.k;
  const view = {
    minX: -t.x / t.k - pad,
    minY: -t.y / t.k - pad,
    maxX: (width - t.x) / t.k + pad,
    maxY: (height - t.y) / t.k + pad,
  };

  zones.delete(model);
  if (scene.networks && !scene.timeAxis) drawZones(ctx, scene.networks, scene);
  if (scene.groups && scene.groups.length > 0) drawGroups(ctx, scene.groups, scene);
  if (scene.timeAxis && scene.blockStripes) drawBlockStripes(ctx, scene, scene.timeAxis, view);
  const fade = scene.fade ?? null;
  const laneTagList: LaneTag[] = [];
  const lanes: GraphNode[] = [];
  const fadedLanes: GraphNode[] = [];
  if (scene.timeAxis) {
    for (const node of model.nodes) {
      if (node.y + node.r < view.minY || node.y - node.r > view.maxY) continue;
      const faded = fade && !fade.nodes.has(node.id) && node.id !== scene.activeId && !scene.highlightNodes?.has(node.id);
      (faded ? fadedLanes : lanes).push(node);
    }
  }
  const fadedLinks: GraphLink[] = [];
  const fadedNodes: GraphNode[] = [];

  const laneColumn = scene.timeAxis ? timelineColumn(model, scene.timeAxis) : null;
  const highlightLinks = scene.highlightLinks;
  const dimmed: GraphLink[] = [];
  const lit: GraphLink[] = [];
  for (const link of model.links) {
    if (!linkInView(link, view, laneColumn?.links.get(link))) continue;
    if (fade && !fade.links.has(link.id) && !scene.selectedLinkIds?.has(link.id) && !highlightLinks?.has(link.id)) {
      fadedLinks.push(link);
      continue;
    }
    if ((highlightLinks && highlightLinks.has(link.id)) || scene.selectedLinkIds?.has(link.id)) lit.push(link);
    else dimmed.push(link);
  }

  const visible: GraphNode[] = [];
  for (const node of model.nodes) {
    if (
      node.x + node.r < view.minX ||
      node.x - node.r > view.maxX ||
      node.y + node.r < view.minY ||
      node.y - node.r > view.maxY
    ) {
      continue;
    }
    const pinned = node.id === scene.activeId;
    if (fade && !fade.nodes.has(node.id) && !pinned && !scene.highlightNodes?.has(node.id)) {
      fadedNodes.push(node);
      continue;
    }
    visible.push(node);
  }

  if (fade && (fadedLinks.length > 0 || fadedNodes.length > 0 || fadedLanes.length > 0) && fade.opacity > 0.001) {
    const layer = layerFor(Math.round(width * dpr), Math.round(height * dpr));
    if (layer) {
      layer.setTransform(1, 0, 0, 1, 0, 0);
      layer.clearRect(0, 0, layer.canvas.width, layer.canvas.height);
      layer.setTransform(dpr * t.k, 0, 0, dpr * t.k, dpr * t.x, dpr * t.y);
      layer.lineCap = 'round';
      if (scene.timeAxis) drawLanes(layer, fadedLanes, scene, scene.timeAxis, 1, laneTagList);
      drawLinks(layer, fadedLinks, scene, 1, false);
      drawNodes(layer, fadedNodes, scene, 1);

      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = fade.opacity;
      if (fade.blur > 0) ctx.filter = `blur(${(fade.blur * dpr).toFixed(1)}px)`;
      ctx.drawImage(layer.canvas, 0, 0);
      ctx.restore();
    }
  }

  const contextAlpha = 1 - DIM * scene.focusMix;
  if (scene.timeAxis) {
    const lit = scene.highlightNodes;
    if (lit) {
      drawLanes(ctx, lanes.filter((node) => !lit.has(node.id)), scene, scene.timeAxis, contextAlpha, laneTagList);
      drawLanes(ctx, lanes.filter((node) => lit.has(node.id)), scene, scene.timeAxis, 1, laneTagList);
    } else {
      drawLanes(ctx, lanes, scene, scene.timeAxis, 1, laneTagList);
    }
    laneTags.set(model, laneTagList);
  }
  const transfers = scene.showTransfers !== false;
  if (transfers) {
    drawLinks(ctx, dimmed, scene, contextAlpha, false);
    drawLinks(ctx, lit, scene, 1, true);
  }

  if (transfers && scene.showFlow && lit.length > 0 && lit.length <= 400) {
    for (const link of lit) drawFlow(ctx, link, scene);
  }

  if (scene.entityLinks && scene.entityLinks.length > 0) drawEntityLinks(ctx, scene.entityLinks, scene);

  const highlightNodes = scene.highlightNodes;
  if (highlightNodes) {
    drawNodes(ctx, visible.filter((node) => !highlightNodes.has(node.id)), scene, contextAlpha);
    drawNodes(ctx, visible.filter((node) => highlightNodes.has(node.id)), scene, 1);
  } else {
    drawNodes(ctx, visible, scene, 1);
  }

  const taken = drawLabels(ctx, visible, scene);
  if (transfers) drawLegLabels(ctx, lit, scene, taken);
  ctx.restore();

  if (scene.timeAxis) drawTimeAxis(ctx, scene.timeAxis, scene);
  if (scene.timeAxis && scene.blockNumbers) drawBlockNumbers(ctx, scene, scene.timeAxis);
}

const ENTITY_LINK_LINES = 3;
const SPOT_REACH = 118;
const SPOT_SAMPLES = 14;
const SPOT_LAYERS = 28;
const SPOT_TINT = 0.0048;
const SPOT_CORE = 0.35;
const SPOT_SPREAD = 1.65;

interface Spot {
  outline: Array<[number, number]>;
  center: [number, number];
  top: number;
}

function hullOf(points: Array<[number, number]>): Array<[number, number]> {
  const sorted = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (list: Array<[number, number]>) => {
    const out: Array<[number, number]> = [];
    for (const point of list) {
      while (out.length > 1) {
        const [ax, ay] = out[out.length - 2];
        const [bx, by] = out[out.length - 1];
        if ((bx - ax) * (point[1] - ay) - (by - ay) * (point[0] - ax) > 0) break;
        out.pop();
      }
      out.push(point);
    }
    out.pop();
    return out;
  };
  return [...half(sorted), ...half(sorted.reverse())];
}

function spotOf(nodes: GraphNode[], seed: number): Spot {
  const around: Array<[number, number]> = [];
  for (const node of nodes) {
    for (let step = 0; step < SPOT_SAMPLES; step += 1) {
      const angle = (step / SPOT_SAMPLES) * Math.PI * 2;
      const reach = node.r + SPOT_REACH;
      around.push([node.x + Math.cos(angle) * reach, node.y + Math.sin(angle) * reach]);
    }
  }
  const hull = hullOf(around);
  const xs = hull.map((point) => point[0]);
  const ys = hull.map((point) => point[1]);
  const center: [number, number] = [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2];
  const outline: Array<[number, number]> = [];
  hull.forEach(([x, y], index) => {
    const [nextX, nextY] = hull[(index + 1) % hull.length];
    const pieces = Math.max(1, Math.round(Math.hypot(nextX - x, nextY - y) / 60));
    for (let piece = 0; piece < pieces; piece += 1) {
      const at = piece / pieces;
      const px = x + (nextX - x) * at;
      const py = y + (nextY - y) * at;
      const angle = Math.atan2(py - center[1], px - center[0]);
      const wobble = 1 + 0.07 * Math.sin(angle * 3 + seed) + 0.045 * Math.sin(angle * 5 + seed * 2.3);
      outline.push([center[0] + (px - center[0]) * wobble, center[1] + (py - center[1]) * wobble]);
    }
  });
  return {
    outline,
    center,
    top: Math.min(...outline.map((point) => point[1])),
  };
}

function traceSpot(ctx: CanvasRenderingContext2D, outline: Array<[number, number]>): void {
  const middle = (index: number): [number, number] => {
    const [x, y] = outline[index % outline.length];
    const [nextX, nextY] = outline[(index + 1) % outline.length];
    return [(x + nextX) / 2, (y + nextY) / 2];
  };
  ctx.beginPath();
  ctx.moveTo(...middle(outline.length - 1));
  outline.forEach(([x, y], index) => ctx.quadraticCurveTo(x, y, ...middle(index)));
  ctx.closePath();
}

function drawZones(ctx: CanvasRenderingContext2D, networks: Networks, scene: Scene): void {
  const { transform: t, model } = scene;
  const members = new Map<number, GraphNode[]>();
  for (const node of model.nodes) {
    const chain = networks.of.get(node.id);
    if (chain === undefined) continue;
    const own = members.get(chain);
    if (own) own.push(node);
    else members.set(chain, [node]);
  }

  const unit = 1 / t.k;
  networks.zones.forEach((zone, index) => {
    const nodes = members.get(zone.chain);
    if (!nodes) return;
    const spot = spotOf(nodes, index * 2.1 + 0.7);

    ctx.fillStyle = zone.color;
    ctx.globalAlpha = SPOT_TINT;
    for (let layer = 0; layer < SPOT_LAYERS; layer += 1) {
      const grow = SPOT_CORE + (SPOT_SPREAD - SPOT_CORE) * (layer / (SPOT_LAYERS - 1));
      ctx.save();
      ctx.translate(spot.center[0], spot.center[1]);
      ctx.scale(grow, grow);
      ctx.translate(-spot.center[0], -spot.center[1]);
      traceSpot(ctx, spot.outline);
      ctx.fill();
      ctx.restore();
    }
    ctx.globalAlpha = 1;

    const size = Math.max(30, 12 * unit);
    ctx.save();
    ctx.font = `600 ${size}px ${FONT}`;
    ctx.letterSpacing = `${size * 0.42}px`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillStyle = zone.color;
    ctx.globalAlpha = 0.24;
    ctx.fillText(zone.name.replace(/ Mainnet$/, '').toUpperCase(), spot.center[0] + size * 0.21, spot.top + size);
    ctx.restore();
  });
}


export function findEntityLinkAt(
  links: SceneEntityLink[],
  world: { x: number; y: number },
  scale: number,
  part: 'label' | 'line',
): SceneEntityLink | null {
  let best: SceneEntityLink | null = null;
  let bestDistance = 6 / scale;
  for (const link of links) {
    if (link.source === link.target) continue;
    const { source, target } = link;
    if (part === 'label') {
      if (scale < 0.25) continue;
      const rows = Math.min(link.lines.length, ENTITY_LINK_LINES + 1);
      const longest = Math.max(...link.lines.slice(0, ENTITY_LINK_LINES).map((line) => translated(line).length));
      const dx = Math.abs(world.x - (source.x + target.x) / 2);
      const dy = Math.abs(world.y - (source.y + target.y) / 2);
      if (dx <= (longest * 3 + 4) / scale && dy <= (rows * 6.5 + 2) / scale) return link;
      continue;
    }
    const vx = target.x - source.x;
    const vy = target.y - source.y;
    const length = vx * vx + vy * vy;
    if (length === 0) continue;
    const along = Math.max(0, Math.min(1, ((world.x - source.x) * vx + (world.y - source.y) * vy) / length));
    const distance = Math.hypot(world.x - source.x - vx * along, world.y - source.y - vy * along);
    if (distance < bestDistance) {
      best = link;
      bestDistance = distance;
    }
  }
  return best;
}

function drawEntityLinks(ctx: CanvasRenderingContext2D, links: SceneEntityLink[], scene: Scene): void {
  const { transform: t, palette } = scene;
  const color = palette.focus;
  ctx.save();
  ctx.lineWidth = 1.6 / t.k;
  ctx.setLineDash([7 / t.k, 5 / t.k]);
  ctx.strokeStyle = withAlpha(color, 0.85);
  ctx.beginPath();
  for (const link of links) {
    if (link.source === link.target) continue;
    ctx.moveTo(link.source.x, link.source.y);
    ctx.lineTo(link.target.x, link.target.y);
  }
  ctx.stroke();
  for (const link of links) {
    if (!link.lit || link.source === link.target) continue;
    ctx.lineWidth = 3.2 / t.k;
    ctx.strokeStyle = withAlpha(color, 1);
    ctx.beginPath();
    ctx.moveTo(link.source.x, link.source.y);
    ctx.lineTo(link.target.x, link.target.y);
    ctx.stroke();
  }
  ctx.setLineDash([]);

  const fontPx = 10;
  if (t.k < 0.25) {
    ctx.restore();
    return;
  }
  ctx.font = `500 ${fontPx / t.k}px ${FONT}`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  const lineHeight = (fontPx + 3) / t.k;
  for (const link of links) {
    if (link.source === link.target) continue;
    const shown = link.lines.slice(0, ENTITY_LINK_LINES).map((line) => translated(line));
    if (link.lines.length > ENTITY_LINK_LINES) shown.push(translated(`+${link.lines.length - ENTITY_LINK_LINES} more`));
    const mx = (link.source.x + link.target.x) / 2;
    const my = (link.source.y + link.target.y) / 2 - ((shown.length - 1) * lineHeight) / 2;
    shown.forEach((line, index) => {
      const y = my + index * lineHeight;
      ctx.strokeStyle = withAlpha(palette.plane, 0.92);
      ctx.lineWidth = 3.5 / t.k;
      ctx.strokeText(line, mx, y);
      ctx.fillStyle = withAlpha(color, 1);
      ctx.fillText(line, mx, y);
    });
  }
  ctx.restore();
}

function drawTimeAxis(ctx: CanvasRenderingContext2D, axis: TimeScale, scene: Scene): void {
  const { transform: t, palette, width, height, dpr } = scene;
  const band = axis.ticks.some((tick) => tick.block) ? 24 : 14;
  const rows = band > 14 ? 2 : 1;
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = withAlpha(palette.surface, 0.86);
  ctx.fillRect(0, 0, width, band);
  ctx.strokeStyle = withAlpha(palette.inkMuted, 0.35);
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(0, band + 0.5);
  ctx.lineTo(width, band + 0.5);
  ctx.stroke();

  ctx.font = `500 9px ${FONT}`;
  ctx.textBaseline = 'middle';
  ctx.textAlign = 'center';
  let lastRight = -Infinity;
  let lastBlockRight = -Infinity;
  for (const tick of axis.ticks) {
    const sx = tick.x * t.k + t.x;
    if (sx < -40 || sx > width + 40) continue;
    ctx.strokeStyle = withAlpha(palette.grid, 0.9);
    ctx.setLineDash([2, 4]);
    ctx.beginPath();
    ctx.moveTo(sx + 0.5, band);
    ctx.lineTo(sx + 0.5, height);
    ctx.stroke();
    ctx.setLineDash([]);
    const w = ctx.measureText(tick.label).width;
    const rowY = rows === 2 ? 7 : band / 2;
    if (sx - w / 2 >= lastRight + 8) {
      ctx.fillStyle = palette.inkSecondary;
      ctx.fillText(tick.label, sx, rowY);
      lastRight = sx + w / 2;
    }
    if (rows === 2 && tick.block) {
      const bw = ctx.measureText(tick.block).width;
      if (sx - bw / 2 >= lastBlockRight + 8) {
        ctx.fillStyle = palette.inkMuted;
        ctx.fillText(tick.block, sx, 18);
        lastBlockRight = sx + bw / 2;
      }
    }
  }
  ctx.fillStyle = withAlpha(palette.inkMuted, 0.9);
  for (const gap of axis.breaks) {
    const sx = gap.x * t.k + t.x;
    if (sx < 0 || sx > width) continue;
    ctx.fillText(`⋯ ${gap.label}`, sx, band + 8);
  }
  ctx.restore();
}

const HULL_PAD = 16;
const HULL_SAMPLES = 10;
const SHARED_SHIFT = 0.6;
const WARNING_COLOR = '#d03b3b';

function hull(points: Array<[number, number]>): Array<[number, number]> {
  const sorted = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  if (sorted.length < 3) return sorted;
  const cross = (o: [number, number], a: [number, number], b: [number, number]) =>
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
  const lower: Array<[number, number]> = [];
  for (const point of sorted) {
    while (lower.length >= 2 && cross(lower[lower.length - 2], lower[lower.length - 1], point) <= 0) lower.pop();
    lower.push(point);
  }
  const upper: Array<[number, number]> = [];
  for (let index = sorted.length - 1; index >= 0; index -= 1) {
    const point = sorted[index];
    while (upper.length >= 2 && cross(upper[upper.length - 2], upper[upper.length - 1], point) <= 0) upper.pop();
    upper.push(point);
  }
  upper.pop();
  lower.pop();
  return lower.concat(upper);
}

const SPLIT_GAP = 140;
const SPLIT_CELL = SPLIT_GAP + 64;
const zones = new WeakMap<GraphModel, Array<{ id: string; outline: Array<[number, number]> }>>();

export function groupsAt(model: GraphModel, world: { x: number; y: number }): string[] {
  const found = new Set<string>();
  for (const { id, outline } of zones.get(model) ?? []) {
    let inside = false;
    for (let i = 0, j = outline.length - 1; i < outline.length; j = i++) {
      const [ax, ay] = outline[i];
      const [bx, by] = outline[j];
      if (ay > world.y !== by > world.y && world.x < ((bx - ax) * (world.y - ay)) / (by - ay) + ax) inside = !inside;
    }
    if (inside) found.add(id);
  }
  return [...found];
}

function clusters(nodes: GraphNode[]): GraphNode[][] {
  const parent = nodes.map((_, index) => index);
  const root = (index: number): number => {
    while (parent[index] !== index) {
      parent[index] = parent[parent[index]];
      index = parent[index];
    }
    return index;
  };
  const cells = new Map<string, number[]>();
  nodes.forEach((node, index) => {
    const column = Math.floor(node.x / SPLIT_CELL);
    const row = Math.floor(node.y / SPLIT_CELL);
    for (let dx = -1; dx <= 1; dx += 1) {
      for (let dy = -1; dy <= 1; dy += 1) {
        for (const other of cells.get(`${column + dx}:${row + dy}`) ?? []) {
          const near = nodes[other];
          if (Math.hypot(node.x - near.x, node.y - near.y) - node.r - near.r <= SPLIT_GAP) parent[root(index)] = root(other);
        }
      }
    }
    const key = `${column}:${row}`;
    const cell = cells.get(key);
    if (cell) cell.push(index);
    else cells.set(key, [index]);
  });
  const out = new Map<number, GraphNode[]>();
  nodes.forEach((node, index) => {
    const id = root(index);
    const members = out.get(id);
    if (members) members.push(node);
    else out.set(id, [node]);
  });
  return [...out.values()];
}

function drawGroups(ctx: CanvasRenderingContext2D, groups: SceneGroup[], scene: Scene): void {
  const { transform: t } = scene;
  const labels: Array<{ name: string; color: string; x: number; y: number }> = [];
  const found: Array<{ id: string; outline: Array<[number, number]> }> = [];
  zones.set(scene.model, found);

  const owners = new Map<string, string[]>();
  for (const group of groups) {
    for (const node of group.nodes) {
      const ids = owners.get(node.id);
      if (!ids) owners.set(node.id, [group.id]);
      else if (!ids.includes(group.id)) ids.push(group.id);
    }
  }

  for (const group of groups) {
    ctx.strokeStyle = withAlpha(group.color, 0.32);
    ctx.lineWidth = 7 / t.k;
    for (const link of group.links) {
      ctx.beginPath();
      if (link.selfLoop) {
        const { cx, cy, r } = loopGeometry(link.source);
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
      } else {
        const { cx, cy } = controlPoint(link);
        ctx.moveTo(link.source.x, link.source.y);
        ctx.quadraticCurveTo(cx, cy, link.target.x, link.target.y);
      }
      ctx.stroke();
    }

    if (group.nodes.length === 0) continue;
    const lit = scene.litGroups?.has(group.id) === true;
    for (const members of group.split ? clusters(group.nodes) : [group.nodes]) {
      const points: Array<[number, number]> = [];
      for (const node of members) {
        const pad = HULL_PAD / Math.sqrt(t.k);
        const radius = node.r + pad;
        const ids = owners.get(node.id) ?? [];
        const shift = ids.length > 1 ? pad * SHARED_SHIFT : 0;
        const toward = Math.PI + (ids.indexOf(group.id) / Math.max(ids.length, 1)) * Math.PI * 2;
        const x = node.x + Math.cos(toward) * shift;
        const y = node.y + Math.sin(toward) * shift;
        for (let step = 0; step < HULL_SAMPLES; step += 1) {
          const angle = (step / HULL_SAMPLES) * Math.PI * 2;
          points.push([x + Math.cos(angle) * radius, y + Math.sin(angle) * radius]);
        }
      }
      const outline = hull(points);
      if (outline.length < 3) continue;

      ctx.beginPath();
      ctx.moveTo(outline[0][0], outline[0][1]);
      for (const [x, y] of outline.slice(1)) ctx.lineTo(x, y);
      ctx.closePath();
      found.push({ id: group.id, outline });
      ctx.fillStyle = withAlpha(group.color, lit ? 0.22 : 0.09);
      ctx.fill();
      ctx.setLineDash([6 / t.k, 4 / t.k]);
      ctx.strokeStyle = withAlpha(group.color, lit ? 1 : 0.7);
      ctx.lineWidth = (lit ? 2.8 : 1.4) / t.k;
      ctx.stroke();
      ctx.setLineDash([]);

      const top = outline.reduce((best, point) => (point[1] < best[1] ? point : best), outline[0]);
      labels.push({ name: group.name, color: group.color, x: top[0], y: top[1] - 4 / t.k });
    }
  }

  const size = 11 / t.k;
  const gap = 2 / t.k;
  ctx.font = `600 ${size}px ${FONT}`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'bottom';
  const placed: Array<{ left: number; right: number; top: number; bottom: number }> = [];
  for (const label of labels) {
    const half = ctx.measureText(label.name).width / 2;
    let y = label.y;
    for (let attempt = 0; attempt < labels.length; attempt += 1) {
      const hit = placed.find((box) => label.x - half < box.right && label.x + half > box.left && y - size < box.bottom && y > box.top);
      if (!hit) break;
      y = hit.top - gap;
    }
    placed.push({ left: label.x - half, right: label.x + half, top: y - size, bottom: y });
    ctx.fillStyle = withAlpha(label.color, 0.95);
    ctx.fillText(label.name, label.x, y);
  }
}

function linkInView(
  link: GraphLink,
  view: { minX: number; minY: number; maxX: number; maxY: number },
  span?: { min: number; max: number },
): boolean {
  const minX = span ? span.min : Math.min(link.source.x, link.target.x);
  const maxX = span ? span.max : Math.max(link.source.x, link.target.x);
  const minY = Math.min(link.source.y, link.target.y);
  const maxY = Math.max(link.source.y, link.target.y);
  return !(maxX < view.minX || minX > view.maxX || maxY < view.minY || minY > view.maxY);
}

function drawGrid(ctx: CanvasRenderingContext2D, scene: Scene): void {
  const { transform: t, palette, width, height } = scene;
  let step = 80;
  while (step * t.k < 40) step *= 2;
  while (step * t.k > 140) step /= 2;

  const startX = Math.floor((-t.x / t.k) / step) * step;
  const startY = Math.floor((-t.y / t.k) / step) * step;
  const endX = (width - t.x) / t.k;
  const endY = (height - t.y) / t.k;

  ctx.save();
  ctx.fillStyle = palette.grid;
  ctx.beginPath();
  for (let wx = startX; wx <= endX; wx += step) {
    for (let wy = startY; wy <= endY; wy += step) {
      const sx = wx * t.k + t.x;
      const sy = wy * t.k + t.y;
      ctx.moveTo(sx + 1.6, sy);
      ctx.arc(sx, sy, 1.6, 0, Math.PI * 2);
    }
  }
  ctx.fill();
  ctx.restore();
}

const MIN_ARROW_SCREEN_LENGTH = 14;
const MIN_BORDER_SCREEN_RADIUS = 2.5;

interface StrokeBatch {
  style: string;
  width: number;
  pattern: 'solid' | 'dash' | 'dot' | 'sparse';
  path: Path2D;
}

function drawLinks(
  ctx: CanvasRenderingContext2D,
  links: GraphLink[],
  scene: Scene,
  alpha: number,
  lit: boolean,
): void {
  if (alpha <= 0.02 || links.length === 0) return;
  const { transform: t, palette } = scene;
  const strokes = new Map<string, StrokeBatch>();
  const heads = new Map<string, Path2D>();

  for (const link of links) {
    const marked = scene.marked?.links.has(link.id) === true;
    const color = marked ? MARK_COLOR : link.taint === 0 && scene.bridgeLinks?.has(link.id) ? palette.bridge : linkColor(link, palette, lit);
    const tinted = !lit && (link.tone === 'token' || link.tone === 'mixed' || link.tone === 'swap' || link.tone === 'approval');
    const strength = marked ? 0.95 : link.taint > 0 ? 0.35 + 0.6 * link.taint : lit ? 0.92 : tinted ? 0.52 : 0.62;
    const style = withAlpha(color, alpha * (lit ? Math.max(strength, 0.92) : strength));
    const width = Math.round(Math.max(link.width, lit || marked ? 1.6 : 1) * 2) / 2;
    const pattern = link.failed === link.count ? 'sparse' : link.tone === 'swap' || link.tone === 'system' ? 'dot' : isQuiet(link.tone) ? 'dash' : 'solid';
    const key = `${style}|${width}|${pattern}`;
    let batch = strokes.get(key);
    if (!batch) {
      batch = { style, width, pattern, path: new Path2D() };
      strokes.set(key, batch);
    }

    if (link.selfLoop) {
      const { cx, cy, r } = loopGeometry(link.source);
      batch.path.moveTo(cx + r, cy);
      batch.path.arc(cx, cy, r, 0, Math.PI * 2);
      continue;
    }

    if (scene.timeAxis) {
      const column = timelineColumn(scene.model, scene.timeAxis);
      const from = link.source.y;
      const to = link.target.y;
      const span = Math.abs(to - from);
      if (span < 1) continue;
      const down = to > from ? 1 : -1;
      const draw = lit || span * t.k >= MIN_ARROW_SCREEN_LENGTH;
      const fill = withAlpha(color, alpha * (lit ? 0.95 : 0.6));
      let head = heads.get(fill);
      if (!head) {
        head = new Path2D();
        heads.set(fill, head);
      }
      const size = Math.min(9, 4.5 + link.width) / t.k;
      const dot = 2.4 / t.k;
      for (const edge of link.txs) {
        const x = txColumn(column, link, edge);
        batch.path.moveTo(x, from);
        batch.path.lineTo(x, to);
        head.moveTo(x + dot, from);
        head.arc(x, from, dot, 0, Math.PI * 2);
        if (!draw) continue;
        const tipY = to - down * 3 / t.k;
        head.moveTo(x, tipY);
        head.lineTo(x - size * 0.52, tipY - down * size);
        head.lineTo(x + size * 0.52, tipY - down * size);
        head.closePath();
      }
      continue;
    }

    const { cx, cy } = controlPoint(link);
    batch.path.moveTo(link.source.x, link.source.y);
    batch.path.quadraticCurveTo(cx, cy, link.target.x, link.target.y);
    let dx = link.target.x - cx;
    let dy = link.target.y - cy;
    const len = Math.hypot(dx, dy);
    if (len < 1e-3 || (!lit && len * t.k < MIN_ARROW_SCREEN_LENGTH)) continue;
    dx /= len;
    dy /= len;

    const size = Math.min(9, 4.5 + link.width) / t.k;
    const gap = link.target.r + 2.5 / t.k;
    const tipX = link.target.x - dx * gap;
    const tipY = link.target.y - dy * gap;
    const fill = withAlpha(color, alpha * (lit ? 0.95 : 0.6));
    let head = heads.get(fill);
    if (!head) {
      head = new Path2D();
      heads.set(fill, head);
    }
    head.moveTo(tipX, tipY);
    head.lineTo(tipX - dx * size - dy * size * 0.52, tipY - dy * size + dx * size * 0.52);
    head.lineTo(tipX - dx * size + dy * size * 0.52, tipY - dy * size - dx * size * 0.52);
    head.closePath();
  }

  const dash = [6 / t.k, 5 / t.k];
  const dot = [1.5 / t.k, 4 / t.k];
  const sparse = [4 / t.k, 12 / t.k];
  for (const batch of strokes.values()) {
    ctx.strokeStyle = batch.style;
    ctx.lineWidth = batch.width / t.k;
    ctx.setLineDash(batch.pattern === 'dash' ? dash : batch.pattern === 'dot' ? dot : batch.pattern === 'sparse' ? sparse : []);
    ctx.stroke(batch.path);
  }
  ctx.setLineDash([]);
  for (const [fill, head] of heads) {
    ctx.fillStyle = fill;
    ctx.fill(head);
  }
}

function drawSwapCounts(ctx: CanvasRenderingContext2D, nodes: GraphNode[], scene: Scene, alpha: number): void {
  const { transform: t, palette } = scene;
  if (alpha <= 0.02) return;
  ctx.save();
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillStyle = withAlpha(palette.plane, alpha);
  for (const node of nodes) {
    if (node.kind !== 'swap' || node.inCount < 2 || node.r * t.k < 7) continue;
    const text = node.inCount > 999 ? '999+' : String(node.inCount);
    ctx.font = `700 ${node.r * (text.length > 2 ? 0.72 : 0.95)}px ${FONT}`;
    ctx.fillText(text, node.x, node.y);
  }
  ctx.restore();
}

function drawFlow(ctx: CanvasRenderingContext2D, link: GraphLink, scene: Scene): void {
  if (link.selfLoop || scene.timeAxis) return;
  const { transform: t, palette } = scene;
  const count = Math.min(3, 1 + Math.floor(link.count / 3));
  const period = 2100;
  const color = link.taint === 0 && scene.bridgeLinks?.has(link.id) ? palette.bridge : linkColor(link, palette, true);
  const r = Math.max(1.5, link.width * 0.75) / t.k;

  ctx.fillStyle = withAlpha(color, 0.95);
  for (let i = 0; i < count; i += 1) {
    const phase = ((scene.time / period) + i / count) % 1;
    const point = pointOnLink(link, phase);
    ctx.beginPath();
    ctx.arc(point.x, point.y, r, 0, Math.PI * 2);
    ctx.fill();
  }
}

function drawNode(
  ctx: CanvasRenderingContext2D,
  node: GraphNode,
  scene: Scene,
  alpha: number,
): void {
  if (alpha <= 0.02) return;
  const { palette, transform: t } = scene;
  const colors = colorsOf(node, scene);
  const color = colors[0];
  const isActive = node.id === scene.activeId;
  const isSelected = scene.selectedIds?.has(node.id) ?? node.id === scene.selectedId;
  const matched = scene.searchMatches.has(node.id);

  if (isActive || isSelected) {
    ctx.shadowColor = withAlpha(color, 0.55);
    ctx.shadowBlur = 18 / t.k;
  }

  ctx.fillStyle = colors.length > 1 ? split(ctx.createConicGradient(-Math.PI / 2, node.x, node.y), colors, alpha) : withAlpha(color, alpha);
  traceNodeShape(ctx, node, scene.bridges?.has(node.id) ?? false);
  ctx.fill();
  ctx.shadowBlur = 0;

  ctx.strokeStyle = withAlpha(palette.plane, alpha * 0.95);
  ctx.lineWidth = 2 / t.k;
  traceNodeShape(ctx, node, scene.bridges?.has(node.id) ?? false);
  ctx.stroke();

  if (node.root) {
    ctx.strokeStyle = withAlpha(palette.ink, alpha * 0.55);
    ctx.lineWidth = 1.5 / t.k;
    ctx.beginPath();
    ctx.arc(node.x, node.y, node.r + 4 / t.k, 0, Math.PI * 2);
    ctx.stroke();
  }

  if (node.taint === 'seed' || node.taint === 'holder' || node.taint === 'sink' || node.taint === 'origin') {
    ctx.strokeStyle = withAlpha(palette.taint, alpha * 0.9);
    ctx.lineWidth = (node.taint === 'seed' ? 2.5 : 2) / t.k;
    ctx.setLineDash(node.taint === 'sink' ? [3 / t.k, 2.5 / t.k] : node.taint === 'origin' ? [6 / t.k, 2 / t.k] : []);
    ctx.beginPath();
    ctx.arc(node.x, node.y, node.r + (node.root ? 7.5 : 4) / t.k, 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  if (matched || isSelected) {
    ctx.strokeStyle = withAlpha(isSelected ? palette.ink : color, matched ? 0.95 : 0.8);
    ctx.lineWidth = 2 / t.k;
    ctx.beginPath();
    ctx.arc(node.x, node.y, node.r + 6 / t.k, 0, Math.PI * 2);
    ctx.stroke();
  }

  const deanon = scene.deanon?.get(node.id);
  if (deanon !== undefined) {
    const bx = node.x + node.r * 0.72;
    const by = node.y - node.r * 0.72;
    const br = Math.max(node.r * 0.34, 3 / t.k);
    ctx.beginPath();
    ctx.arc(bx, by, br, 0, Math.PI * 2);
    ctx.fillStyle = withAlpha(deanonColor(deanon), alpha);
    ctx.fill();
    ctx.lineWidth = 1.5 / t.k;
    ctx.strokeStyle = withAlpha(palette.plane, alpha * 0.95);
    ctx.stroke();
  }

  if (node.systemLabels.some((label) => label.warning)) {
    const wx = node.x - node.r * 0.72;
    const wy = node.y - node.r * 0.72;
    const wr = Math.max(node.r * 0.4, 4 / t.k);
    ctx.beginPath();
    ctx.arc(wx, wy, wr, 0, Math.PI * 2);
    ctx.fillStyle = withAlpha(WARNING_COLOR, alpha);
    ctx.fill();
    ctx.lineWidth = 1.5 / t.k;
    ctx.strokeStyle = withAlpha(palette.plane, alpha * 0.95);
    ctx.stroke();
    ctx.fillStyle = withAlpha('#ffffff', alpha);
    ctx.fillRect(wx - wr * 0.13, wy - wr * 0.58, wr * 0.26, wr * 0.66);
    ctx.fillRect(wx - wr * 0.13, wy + wr * 0.28, wr * 0.26, wr * 0.26);
  }
}

export function deanonColor(confidence: number): string {
  if (confidence >= 0.75) return '#ef4444';
  if (confidence >= 0.4) return '#f59e0b';
  return '#9ca3af';
}

function colorsOf(node: GraphNode, scene: Scene): readonly string[] {
  if (scene.marked?.nodes.has(node.id)) return [MARK_COLOR];
  const owned = scene.nodeColors?.get(node.id);
  return owned && owned.length > 0 ? owned : scene.bridges?.has(node.id) ? [scene.palette.bridge] : [nodeColor(node, scene.palette)];
}

function split(gradient: CanvasGradient, colors: readonly string[], alpha: number): CanvasGradient {
  colors.forEach((color, index) => {
    gradient.addColorStop(index / colors.length, withAlpha(color, alpha));
    gradient.addColorStop((index + 1) / colors.length, withAlpha(color, alpha));
  });
  return gradient;
}

function plainNode(node: GraphNode, scene: Scene): boolean {
  return !node.root
    && colorsOf(node, scene).length === 1
    && node.id !== scene.activeId
    && !(scene.selectedIds?.has(node.id) ?? node.id === scene.selectedId)
    && !scene.searchMatches.has(node.id)
    && !scene.deanon?.has(node.id)
    && !node.systemLabels.some((label) => label.warning);
}

function drawNodes(
  ctx: CanvasRenderingContext2D,
  nodes: GraphNode[],
  scene: Scene,
  alpha: number,
): void {
  if (alpha <= 0.02 || nodes.length === 0 || scene.timeAxis) return;
  const { palette, transform: t } = scene;
  const fills = new Map<string, Path2D>();
  const borders = new Path2D();
  let bordered = false;
  const special: GraphNode[] = [];
  const mask = alpha < 1 ? new Path2D() : null;

  for (const node of nodes) {
    const bridge = scene.bridges?.has(node.id) ?? false;
    if (mask) addNodeShape(mask, node, bridge);
    if (!plainNode(node, scene)) {
      special.push(node);
      continue;
    }
    const fill = withAlpha(colorsOf(node, scene)[0], alpha);
    let path = fills.get(fill);
    if (!path) {
      path = new Path2D();
      fills.set(fill, path);
    }
    addNodeShape(path, node, bridge);
    if (node.r * t.k >= MIN_BORDER_SCREEN_RADIUS) {
      addNodeShape(borders, node, bridge);
      bordered = true;
    }
  }

  if (mask) {
    ctx.fillStyle = palette.plane;
    ctx.fill(mask);
  }
  for (const [fill, path] of fills) {
    ctx.fillStyle = fill;
    ctx.fill(path);
  }
  if (bordered) {
    ctx.strokeStyle = withAlpha(palette.plane, alpha * 0.95);
    ctx.lineWidth = 2 / t.k;
    ctx.stroke(borders);
  }
  for (const node of special) drawNode(ctx, node, scene, alpha);
  drawSwapCounts(ctx, nodes, scene, alpha);
}

function diamond(path: Path2D | CanvasRenderingContext2D, node: GraphNode): void {
  const s = node.r * 1.2;
  path.moveTo(node.x, node.y - s);
  path.lineTo(node.x + s, node.y);
  path.lineTo(node.x, node.y + s);
  path.lineTo(node.x - s, node.y);
  path.closePath();
}

function hexagon(path: Path2D | CanvasRenderingContext2D, node: GraphNode): void {
  const s = node.r * 1.15;
  for (let corner = 0; corner < 6; corner += 1) {
    const angle = (corner * Math.PI) / 3;
    const x = node.x + Math.cos(angle) * s;
    const y = node.y + Math.sin(angle) * s;
    if (corner === 0) path.moveTo(x, y);
    else path.lineTo(x, y);
  }
  path.closePath();
}

function addNodeShape(path: Path2D, node: GraphNode, bridge: boolean): void {
  if (bridge) {
    hexagon(path, node);
    return;
  }
  if (node.kind === 'contract') {
    const s = node.r * 0.92;
    path.roundRect(node.x - s, node.y - s, s * 2, s * 2, Math.min(3, s * 0.35));
  } else if (node.kind === 'swap') {
    diamond(path, node);
  } else {
    path.moveTo(node.x + node.r, node.y);
    path.arc(node.x, node.y, node.r, 0, Math.PI * 2);
  }
}

function traceNodeShape(ctx: CanvasRenderingContext2D, node: GraphNode, bridge: boolean): void {
  ctx.beginPath();
  if (bridge) {
    hexagon(ctx, node);
    return;
  }
  if (node.kind === 'contract') {
    const s = node.r * 0.92;
    const radius = Math.min(3, s * 0.35);
    ctx.roundRect(node.x - s, node.y - s, s * 2, s * 2, radius);
  } else if (node.kind === 'swap') {
    diamond(ctx, node);
  } else {
    ctx.arc(node.x, node.y, node.r, 0, Math.PI * 2);
  }
}

interface LabelBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

function drawLabels(
  ctx: CanvasRenderingContext2D,
  visible: GraphNode[],
  scene: Scene,
): LabelBox[] {
  if (scene.labelMode === 'none' || scene.timeAxis) return [];
  const { transform: t, palette } = scene;
  const fontPx = 11;
  const highlight = scene.highlightNodes;

  const candidates = visible.filter((node) => {
    if (highlight?.has(node.id)) return true;
    if (node.id === scene.selectedId || node.id === scene.activeId) return true;
    if (scene.searchMatches.has(node.id)) return true;
    if (scene.labelMode === 'all') return true;
    if (highlight) return false;

    return node.r * t.k > 11;
  });

  candidates.sort((a, b) => b.r - a.r);
  const docked = docksOf(scene.model).homeOf;
  const taken: LabelBox[] = [];
  ctx.font = `500 ${fontPx / t.k}px ${FONT}`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'top';
  ctx.lineJoin = 'round';

  let drawn = 0;
  for (const node of candidates) {
    if (drawn >= MAX_LABELS) break;
    const text = scene.nodeLabels?.get(node.id) ?? addressName(node.id, 6, 4);
    const w = labelWidth(ctx, text, fontPx) / t.k;
    const h = fontPx / t.k;
    const x = node.x;
    const above = docked?.has(node.id) === true;
    const y = above ? node.y - node.r * 1.2 - (fontPx + 4) / t.k : node.y + node.r + 4 / t.k;
    const box: LabelBox = { x: x - w / 2, y, w, h };
    if (taken.some((other) => overlaps(box, other))) continue;
    taken.push(box);

    const lit = !highlight || highlight.has(node.id);

    ctx.strokeStyle = withAlpha(palette.plane, lit ? 0.9 : 0.5);
    ctx.lineWidth = 3 / t.k;
    ctx.strokeText(text, x, y);
    ctx.fillStyle = withAlpha(
      node.id === scene.selectedId ? palette.ink : palette.inkSecondary,
      lit ? 1 : 1 - DIM * scene.focusMix,
    );
    ctx.fillText(text, x, y);
    drawn += 1;
  }
  return taken;
}

const LEG_LINES = 2;
const LEG_MIN_LENGTH = 90;
const legTexts = new WeakMap<GraphLink, LegLabel[]>();

function drawLegLabels(ctx: CanvasRenderingContext2D, links: GraphLink[], scene: Scene, taken: LabelBox[]): void {
  if (scene.labelMode === 'none' || scene.timeAxis) return;
  const { transform: t, palette } = scene;
  const fontPx = 10;
  const line = (fontPx + 3) / t.k;
  ctx.font = `500 ${fontPx / t.k}px ${FONT}`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  for (const link of links) {
    if (link.swaps === 0 || link.selfLoop) continue;
    const gap = Math.hypot(link.target.x - link.source.x, link.target.y - link.source.y) - link.source.r - link.target.r;
    if (gap * t.k < LEG_MIN_LENGTH) continue;
    let legs = legTexts.get(link);
    if (!legs) {
      legs = legLabels(link.txs);
      legTexts.set(link, legs);
    }
    if (legs.length === 0) continue;
    const shown = legs.slice(0, LEG_LINES).map(({ role, amount }) => `${translated(role)} ${amount}`);
    if (legs.length > LEG_LINES) shown.push(`+${legs.length - LEG_LINES}`);
    const width = Math.max(...shown.map((text) => labelWidth(ctx, text, fontPx))) / t.k;
    const height = shown.length * line;
    const spot = [0.5, 0.38, 0.62]
      .map((at) => pointOnLink(link, at))
      .find(({ x, y }) => !taken.some((other) => overlaps({ x: x - width / 2, y: y - height / 2, w: width, h: height }, other)));
    if (!spot) continue;
    taken.push({ x: spot.x - width / 2, y: spot.y - height / 2, w: width, h: height });
    shown.forEach((text, index) => {
      const y = spot.y - height / 2 + (index + 0.5) * line;
      ctx.strokeStyle = withAlpha(palette.plane, 0.92);
      ctx.lineWidth = 3.5 / t.k;
      ctx.strokeText(text, spot.x, y);
      ctx.fillStyle = withAlpha(palette.swap, 1);
      ctx.fillText(text, spot.x, y);
    });
  }
}

const LABEL_WIDTH_LIMIT = 20_000;
const labelWidths = new Map<string, number>();

function labelWidth(ctx: CanvasRenderingContext2D, text: string, fontPx: number): number {
  const cached = labelWidths.get(text);
  if (cached !== undefined) return cached;
  const font = ctx.font;
  ctx.font = `500 ${fontPx}px ${FONT}`;
  const width = ctx.measureText(text).width;
  ctx.font = font;
  if (labelWidths.size >= LABEL_WIDTH_LIMIT) labelWidths.clear();
  labelWidths.set(text, width);
  return width;
}

function overlaps(a: LabelBox, b: LabelBox): boolean {
  return !(a.x + a.w < b.x || b.x + b.w < a.x || a.y + a.h < b.y || b.y + b.h < a.y);
}

export function findNodeAt(
  model: GraphModel,
  world: { x: number; y: number },
  scale: number,
  axis: TimeScale | null = null,
): GraphNode | null {
  const slack = 5 / scale;
  if (axis) {
    const tags = laneTags.get(model) ?? [];
    for (const tag of tags) {
      if (tag.band) continue;
      if (world.x >= tag.x - slack && world.x <= tag.x + tag.w + slack && world.y >= tag.y - slack && world.y <= tag.y + tag.h + slack) return tag.node;
    }
    if (findLinkAt(model, world, scale, axis)) return null;
    for (const tag of tags) {
      if (!tag.band) continue;
      if (world.x >= tag.x - slack && world.x <= tag.x + tag.w + slack && world.y >= tag.y - slack && world.y <= tag.y + tag.h + slack) return tag.node;
    }
    return null;
  }
  let best: GraphNode | null = null;
  let bestDistance = Infinity;
  for (const node of model.nodes) {
    const reach = node.r + slack;
    const dx = node.x - world.x;
    const dy = node.y - world.y;
    const distance = dx * dx + dy * dy;
    if (distance <= reach * reach && distance < bestDistance) {
      best = node;
      bestDistance = distance;
    }
  }
  return best;
}

const LOOP_REACH = 20;

export function findLinkAt(
  model: GraphModel,
  world: { x: number; y: number },
  scale: number,
  axis: TimeScale | null = null,
): GraphLink | null {
  const tolerance = 6 / scale;
  let best: GraphLink | null = null;
  let bestDistance = tolerance * tolerance;
  const column = axis ? timelineColumn(model, axis) : null;
  for (const link of model.links) {
    if (axis && column && !link.selfLoop) {
      const span = column.links.get(link);
      if (!span) continue;
      if (
        world.x < span.min - tolerance
        || world.x > span.max + tolerance
        || world.y < Math.min(link.source.y, link.target.y) - tolerance
        || world.y > Math.max(link.source.y, link.target.y) + tolerance
      ) continue;
      for (const edge of link.txs) {
        const d = Math.abs(world.x - txColumn(column, link, edge));
        if (d * d < bestDistance) {
          best = link;
          bestDistance = d * d;
        }
      }
      continue;
    }
    const reach = tolerance + LOOP_REACH + link.source.r * 3
      + Math.abs(link.curve) * Math.hypot(link.target.x - link.source.x, link.target.y - link.source.y);
    if (
      world.x < Math.min(link.source.x, link.target.x) - reach
      || world.x > Math.max(link.source.x, link.target.x) + reach
      || world.y < Math.min(link.source.y, link.target.y) - reach
      || world.y > Math.max(link.source.y, link.target.y) + reach
    ) continue;
    if (link.selfLoop) {
      const { cx, cy, r } = loopGeometry(link.source);
      const d = Math.abs(Math.hypot(world.x - cx, world.y - cy) - r);
      if (d * d < bestDistance) {
        best = link;
        bestDistance = d * d;
      }
      continue;
    }

    let previous = pointOnLink(link, 0);
    for (let i = 1; i <= 8; i += 1) {
      const current = pointOnLink(link, i / 8);
      const d = distanceToSegment(world, previous, current);
      if (d < bestDistance) {
        best = link;
        bestDistance = d;
      }
      previous = current;
    }
  }
  return best;
}

function distanceToSegment(
  p: { x: number; y: number },
  a: { x: number; y: number },
  b: { x: number; y: number },
): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const lengthSq = dx * dx + dy * dy;
  const t = lengthSq === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / lengthSq));
  const px = a.x + t * dx - p.x;
  const py = a.y + t * dy - p.y;
  return px * px + py * py;
}

export function contentBounds(model: GraphModel): {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
} | null {
  if (model.nodes.length === 0) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const node of model.nodes) {
    minX = Math.min(minX, node.x - node.r);
    minY = Math.min(minY, node.y - node.r);
    maxX = Math.max(maxX, node.x + node.r);
    maxY = Math.max(maxY, node.y + node.r);
  }
  return { minX, minY, maxX, maxY };
}
