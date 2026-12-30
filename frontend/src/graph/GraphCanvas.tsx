import { useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from 'react';
import { assignLanes, laneGap } from './timelineLanes';
import { txKey, type HoverBus } from './hoverBus';
import { useLanguage } from '../i18n';
import {
  forceCollide,
  forceLink,
  forceManyBody,
  forceSimulation,
  forceX,
  forceY,
  type Simulation,
} from 'd3-force';
import { marqueeModeOf, modeOf, type SelectMode } from '../lib/selection';

import { formatCount, formatEth, formatUnits, shortAddress } from '../lib/format';
import type { VizPalette } from '../lib/theme';
import { Dot } from '../components/ui';
import { WarningTags } from '../components/WarningTags';
import { Fiat } from '../components/Fiat';
import { LinkActs } from '../components/LinkActs';
import { toneLabel } from './toneLabel';
import {
  contentBounds,
  drawScene,
  findEntityLinkAt,
  findLinkAt,
  findNodeAt,
  groupsAt,
  toWorld,
  type LabelMode,
  type SceneEntityLink,
  type SceneFade,
  type SceneGroup,
  type Transform,
} from './draw';
import { slotKey, timeScale, type SlotInput, type TimeScale } from './timeScale';
import type { GraphGroup } from '../lib/groups';
import { zoneColumns, type Networks } from './networks';
import { dockReach, docksOf, placeDocked } from './dock';
import { assetLabel, edgesOf, netFlow, withoutNodes, type GraphLink, type GraphModel, type GraphNode } from './model';
import { fontOf, newSeed, type Annotation, type AnnotationKind, type AnnotationStyle, type AnnotationTool } from './annotations';
import { annotationExtent, drawAnnotations, fontSpec, loadAnnotationFonts } from './annotationDraw';
import { bindAnnotation, boundNodes, resolveAnnotations } from './annotationAnchor';
import { annotationHit } from './annotationHit';
import { getPrimarySystemLabel } from './labels';
import { nativeSymbol } from '../lib/chain';
import { edgeSwap, swapSummary } from '../api/edges';
import { bridgeLinks as linksThroughBridges, type Bridges, type BridgeMark, type LinkBridge } from '../lib/bridges';
import { useAddressForm } from '../lib/useAddressForm';
import type { IpWalletLink } from '../api/tls';
import type { NodePlace } from '../lib/canvasHistory';
import { humanize, type GraphEntity } from '../api/registry';
import { addressName } from '../lib/labelDisplay';
import { isOwnSwap, swapsOf, swapTotals } from '../lib/swapNodes';

export interface GraphHandle {
  fit(): void;
  zoomBy(factor: number): void;
  centerOn(id: string): void;
  frame(ids: readonly string[]): void;
  reheat(): void;
  unpinAll(): void;
  place(places: ReadonlyMap<string, NodePlace>): void;
  exportPng(filename: string): void;
  snapshot(keep?: (id: string) => boolean): string | null;
}

type Hover = { type: 'node'; node: GraphNode } | { type: 'link'; link: GraphLink };

interface Props {
  model: GraphModel;
  palette: VizPalette;
  selectedId: string | null;
  selectedIds: Set<string>;
  selectedLinkIds: Set<string>;
  marked?: { nodes: Set<string>; links: Set<string> } | null;
  nodeColors?: ReadonlyMap<string, readonly string[]> | null;
  nodeLabels: Map<string, string>;
  annotationTool: AnnotationTool;
  annotations: Annotation[];
  onAnnotationsChange: (next: Annotation[]) => void;
  annotationStyle: AnnotationStyle;
  searchMatches: Set<string>;
  deanon?: Map<string, number>;
  bridges?: Bridges;
  ipLinks?: Map<string, IpWalletLink[]>;
  entityInfo?: Map<string, GraphEntity[]>;
  labelMode: LabelMode;
  showGrid: boolean;
  showFlow: boolean;
  blockStripes?: boolean;
  blockNumbers?: boolean;
  blockFull?: boolean;
  blockUniform?: boolean;
  frozen: boolean;
  incrementalLayoutVersion: number;
  restoredLayoutVersion?: number;
  steady?: boolean;
  onProbe?: (id: string | null, at: { x: number; y: number } | null, zoom: number, pressed?: boolean) => void;
  groups?: GraphGroup[];
  networks?: Networks | null;
  splitOutlines?: boolean;
  fade?: SceneFade | null;
  showTransfers?: boolean;
  entityLinks?: CanvasEntityLink[];
  activeEntityLink?: string | null;
  onSelectEntityLink?: (id: string) => void;
  layout?: CanvasLayout;
  onSelect: (id: string | null, mode?: SelectMode) => void;
  onSelectLink: (id: string | null, mode?: SelectMode) => void;
  onSelectMany: (ids: Set<string>, mode?: SelectMode) => void;
  onConnect?: (from: string, to: string) => void;
  onMoved?: (before: Map<string, NodePlace>, after: Map<string, NodePlace>) => void;
  connectMode?: boolean;
  cameraKey?: string;
  hoverBus?: HoverBus;
  resolveFocus?: (id: string) => readonly string[];
  follow?: boolean;
  handle: RefObject<GraphHandle | null>;
}

interface SharedLayout {
  moves: number;
  stretch: number;
}

const SHARED = new WeakMap<GraphModel, SharedLayout>();

function sharedOf(model: GraphModel): SharedLayout {
  const known = SHARED.get(model);
  if (known) return known;
  const created = { moves: 0, stretch: 1 };
  SHARED.set(model, created);
  return created;
}

function placeOf(node: GraphNode): NodePlace {
  return { x: node.x, y: node.y, fx: node.fx ?? null, fy: node.fy ?? null };
}

function announceMove(model: GraphModel, stretch?: number) {
  const shared = sharedOf(model);
  shared.moves += 1;
  if (stretch !== undefined) shared.stretch = stretch;
}

function timelineSlots(links: GraphLink[], nodes: GraphNode[]): SlotInput[] {
  const slots = new Map<number, SlotInput>();
  for (const link of links) {
    for (const edge of link.txs) {
      if (!edge.timestamp) continue;
      const key = slotKey(edge.block_number, edge.timestamp);
      const slot = slots.get(key);
      if (slot) {
        slot.count += 1;
        if (edge.timestamp < slot.stamp) slot.stamp = edge.timestamp;
      } else {
        slots.set(key, { block: edge.block_number, stamp: edge.timestamp, count: 1 });
      }
    }
  }
  for (const node of nodes) {
    if (node.firstSeen > 0 && node.firstBlock > 0 && !slots.has(node.firstBlock)) {
      slots.set(node.firstBlock, { block: node.firstBlock, stamp: node.firstSeen, count: 0 });
    }
  }
  return [...slots.values()];
}

export type CanvasLayout = 'graph' | 'timeline';

export interface CanvasEntityLink {
  id: string;
  from: string;
  to: string;
  lines: string[];
  relation: boolean;
  pairs: string[];
}

const linkIndex = new WeakMap<GraphModel, Map<string, GraphLink>>();

function linkById(model: GraphModel, id: string): GraphLink | null {
  let index = linkIndex.get(model);
  if (!index) {
    index = new Map(model.links.map((link) => [link.id, link]));
    linkIndex.set(model, index);
  }
  return index.get(id) ?? null;
}

function linkByTx(model: GraphModel, txs: readonly string[]): GraphLink | null {
  if (txs.length === 0) return null;
  const wanted = new Set(txs);
  return model.links.find((link) => link.txs.some((tx) => wanted.has(txKey(tx.tx_hash)))) ?? null;
}

const MIN_ZOOM = 0.04;
const MAX_ZOOM = 6;
const CLICK_SLOP = 4;

function annotationGeometryBounds(item: Annotation, _transform: Transform) {
  return annotationExtent(item);
}

function annotationBounds(item: Annotation, transform: Transform) {
  const geometry = annotationGeometryBounds(item, transform);
  const pad = 10 / transform.k;
  const minX = geometry.minX - pad; const maxX = geometry.maxX + pad;
  const minY = geometry.minY - pad; const maxY = geometry.maxY + pad;
  return { minX, minY, maxX, maxY };
}

function annotationsGeometryBounds(items: Annotation[], transform: Transform) {
  const boxes = items.map((item) => annotationGeometryBounds(item, transform));
  return { minX: Math.min(...boxes.map((box) => box.minX)), minY: Math.min(...boxes.map((box) => box.minY)), maxX: Math.max(...boxes.map((box) => box.maxX)), maxY: Math.max(...boxes.map((box) => box.maxY)) };
}

const CAMERA_STORAGE_KEY = 'ledgerscope.camera';

function readCamera(key: string): Transform | null {
  try {
    const raw = JSON.parse(localStorage.getItem(key) ?? 'null');
    if (!raw || typeof raw !== 'object') return null;
    const { x, y, k } = raw as Record<string, unknown>;
    if (typeof x !== 'number' || typeof y !== 'number' || typeof k !== 'number') return null;
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(k) || k < MIN_ZOOM || k > MAX_ZOOM) return null;
    return { x, y, k };
  } catch {
    return null;
  }
}

function drawBindHints(ctx: CanvasRenderingContext2D, draft: Annotation, model: GraphModel, transform: Transform, dpr: number, color: string, axis: TimeScale | null) {
  const points = draft.kind === 'arrow' || draft.kind === 'line' ? [{ x: draft.x, y: draft.y }, { x: draft.x2, y: draft.y2 }] : [{ x: draft.x2, y: draft.y2 }];
  const seen = new Set<string>();
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.strokeStyle = color;
  ctx.lineWidth = 2;
  ctx.setLineDash([5, 4]);
  for (const point of points) {
    const node = findNodeAt(model, point, transform.k, axis);
    if (!node || seen.has(node.id)) continue;
    seen.add(node.id);
    ctx.beginPath();
    ctx.arc((node.x ?? 0) * transform.k + transform.x, (node.y ?? 0) * transform.k + transform.y, node.r * transform.k + 6, 0, Math.PI * 2);
    ctx.stroke();
  }
  ctx.restore();
}

function drawAnnotationSelection(ctx: CanvasRenderingContext2D, item: Annotation, transform: Transform, dpr: number, color: string, bound: GraphNode[] = []) {
  const box = annotationBounds(item, transform);
  const x = box.minX * transform.k + transform.x;
  const y = box.minY * transform.k + transform.y;
  const w = (box.maxX - box.minX) * transform.k;
  const h = (box.maxY - box.minY) * transform.k;
  ctx.save(); ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.strokeStyle = color; ctx.lineWidth = 1;
  ctx.setLineDash([4, 3]); ctx.strokeRect(x, y, w, h); ctx.setLineDash([]);
  ctx.fillStyle = color; ctx.fillRect(x + w - 4, y + h - 4, 8, 8);
  for (const node of bound) {
    const nx = (node.x ?? 0) * transform.k + transform.x;
    const ny = (node.y ?? 0) * transform.k + transform.y;
    ctx.setLineDash([2, 4]);
    ctx.beginPath(); ctx.moveTo(x + w / 2, y + h / 2); ctx.lineTo(nx, ny); ctx.stroke();
    ctx.setLineDash([]);
    ctx.beginPath(); ctx.arc(nx, ny, 3, 0, Math.PI * 2); ctx.fill();
  }
  ctx.restore();
}

const RESHAPE_SHARE = 0.15;
const RESHAPE_TICKS = 30;
const FLOW_FRAME_MS = 50;
const HUGE_GRAPH = 2000;
const TAINT_STEP_GAP = 220;

export function GraphCanvas({
  model,
  palette,
  selectedId,
  selectedIds,
  selectedLinkIds,
  marked = null,
  nodeColors = null,
  nodeLabels,
  annotationTool,
  annotations,
  onAnnotationsChange,
  annotationStyle,
  searchMatches,
  deanon,
  bridges = NO_BRIDGES,
  ipLinks,
  entityInfo,
  labelMode,
  showGrid,
  blockStripes = false,
  blockNumbers = false,
  blockFull = false,
  blockUniform = false,
  showFlow,
  frozen,
  incrementalLayoutVersion,
  restoredLayoutVersion = 0,
  steady = false,
  onProbe,
  groups,
  networks = null,
  splitOutlines = false,
  fade = null,
  showTransfers = true,
  entityLinks,
  activeEntityLink = null,
  onSelectEntityLink,
  layout = 'graph',
  onSelect,
  onSelectLink,
  onSelectMany,
  onMoved,
  onConnect,
  connectMode = false,
  cameraKey = CAMERA_STORAGE_KEY,
  hoverBus,
  follow = false,
  resolveFocus,
  handle,
}: Props) {
  const hoverOwner = useId();
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);

  const savedCamera = useRef<Transform | null | undefined>(undefined);
  if (savedCamera.current === undefined) savedCamera.current = readCamera(cameraKey);
  const restoredCamera = useRef(savedCamera.current !== null);
  const transform = useRef<Transform>(savedCamera.current ? { ...savedCamera.current } : { x: 0, y: 0, k: 1 });

  useEffect(() => {
    let last = JSON.stringify(transform.current);
    const timer = window.setInterval(() => {
      const t = transform.current;
      if (!Number.isFinite(t.x) || !Number.isFinite(t.y) || !Number.isFinite(t.k)) return;
      const next = JSON.stringify({ x: t.x, y: t.y, k: t.k });
      if (next === last) return;
      last = next;
      try {
        localStorage.setItem(cameraKey, next);
      } catch {
        return;
      }
    }, 400);
    return () => window.clearInterval(timer);
  }, [cameraKey]);
  const size = useRef({ width: 0, height: 0, dpr: 1 });
  const simulation = useRef<Simulation<GraphNode, GraphLink> | null>(null);
  const renderedModel = useRef<GraphModel | null>(null);
  const handledLayoutVersion = useRef(incrementalLayoutVersion);
  const handledRestoredVersion = useRef(restoredLayoutVersion);
  const layoutKey = layout === 'timeline'
    ? blockUniform ? 'timeline-uniform' : layout
    : networks ? `${layout}:${networks.zones.map((zone) => zone.chain).join(',')}` : layout;
  const handledLayout = useRef(layoutKey);
  const layoutRef = useRef(layout);
  layoutRef.current = layout;

  const hoveredNode = useRef<GraphNode | null>(null);
  const hoveredLink = useRef<GraphLink | null>(null);
  const hoveredZone = useRef<string[]>([]);
  const focusMix = useRef(0);
  const retained = useRef<{ nodes: Set<string>; links: Set<string> } | null>(null);
  const lasso = useRef<Array<{ x: number; y: number }> | null>(null);
  const marquee = useRef<{ x: number; y: number; width: number; height: number } | null>(null);
  const connecting = useRef<{ from: GraphNode; x: number; y: number; over: GraphNode | null } | null>(null);
  const probeRef = useRef(onProbe);
  probeRef.current = onProbe;
  const connectRef = useRef({ onConnect, connectMode });
  connectRef.current = { onConnect, connectMode };
  const draftAnnotation = useRef<Annotation | null>(null);
  const groupPreview = useRef<Annotation[] | null>(null);
  const [textEditor, setTextEditor] = useState<{ x: number; y: number } | null>(null);
  const [selectedAnnotationIds, setSelectedAnnotationIds] = useState<Set<string>>(() => new Set());
  const textInputRef = useRef<HTMLTextAreaElement>(null);
  const dirty = useRef(true);

  const fitMode = useRef<'off' | 'once'>('once');

  const [hover, setHover] = useState<Hover | null>(null);
  const tooltipAt = useRef<{ x: number; y: number } | null>(null);
  const placeTip = useRef<((point: { x: number; y: number }) => void) | null>(null);
  useLayoutEffect(() => {
    if (hover && tooltipAt.current) placeTip.current?.(tooltipAt.current);
  }, [hover]);

  const sceneGroups = useMemo<SceneGroup[]>(() => (groups ?? [])
    .filter((group) => !group.hidden)
    .map((group) => {
      const txs = new Set(group.txs);
      return {
        id: group.id,
        name: group.name,
        color: group.color,
        split: splitOutlines && group.id.startsWith('entity:'),
        nodes: group.nodes.flatMap((id) => {
          const node = model.byId.get(id);
          return node ? [node] : [];
        }),
        links: txs.size === 0 ? [] : model.links.filter((link) => link.txs.some((tx) => txs.has(tx.tx_hash.toLowerCase()))),
      };
    })
    .filter((group) => group.nodes.length > 0 || group.links.length > 0), [groups, model, splitOutlines]);

  const language = useLanguage();
  const sceneEntityLinks = useMemo<SceneEntityLink[]>(() => (entityLinks ?? []).flatMap((link) => {
    const source = model.byId.get(link.from);
    const target = model.byId.get(link.to);
    if (!source || !target || source === target) return [];
    return [{ id: link.id, source, target, lines: link.lines, relation: link.relation, lit: link.id === activeEntityLink }];
  }), [activeEntityLink, entityLinks, model, language]);
  const selectEntityLink = useRef(onSelectEntityLink);
  selectEntityLink.current = onSelectEntityLink;
  const hoveredEntityLink = useRef<string | null>(null);
  const axis = useRef<TimeScale | null>(null);
  const lanesRef = useRef<Map<string, number> | null>(null);
  const laneStretch = useRef(1);
  const seenMoves = useRef(0);

  const movedRef = useRef(onMoved);
  movedRef.current = onMoved;
  const hoverBusRef = useRef(hoverBus);
  hoverBusRef.current = hoverBus;
  const resolveFocusRef = useRef(resolveFocus);
  resolveFocusRef.current = resolveFocus;
  useEffect(() => {
    let alive = true;
    void loadAnnotationFonts().then(() => {
      if (alive) dirty.current = true;
    });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    dirty.current = true;
  }, [resolveFocus]);
  useEffect(() => {
    if (!hoverBus) return;
    const unsubscribe = hoverBus.subscribe(() => {
      if (hoverBus.get().owner !== hoverOwner) dirty.current = true;
    });
    return () => {
      unsubscribe();
      hoverBus.set(hoverOwner, null, null);
    };
  }, [hoverBus, hoverOwner]);

  const bridgeLinks = useMemo(() => linksThroughBridges(model, bridges), [bridges, model]);
  const live = useRef({ bridges, bridgeLinks, nodeColors, model, palette, selectedId, selectedIds, selectedLinkIds, marked, nodeLabels, annotationTool, annotations, annotationStyle, selectedAnnotationIds, searchMatches, deanon, labelMode, showGrid, showFlow, sceneGroups, fade, showTransfers, sceneEntityLinks, blockStripes, blockNumbers, blockFull, networks });
  live.current = { bridges, bridgeLinks, nodeColors, model, palette, selectedId, selectedIds, selectedLinkIds, marked, nodeLabels, annotationTool, annotations, annotationStyle, selectedAnnotationIds, searchMatches, deanon, labelMode, showGrid, showFlow, sceneGroups, fade, showTransfers, sceneEntityLinks, blockStripes, blockNumbers, blockFull, networks };
  useEffect(() => {
    dirty.current = true;
  }, [networks, bridges, bridgeLinks, nodeColors, fade, sceneGroups, palette, selectedId, selectedIds, selectedLinkIds, marked, nodeLabels, annotationTool, annotations, annotationStyle, selectedAnnotationIds, searchMatches, deanon, labelMode, showGrid, showFlow, showTransfers, sceneEntityLinks, blockStripes, blockNumbers, blockFull]);

  const addressForm = useAddressForm();
  useEffect(() => {
    dirty.current = true;
  }, [addressForm]);

  useEffect(() => {
    const nodes = model.nodes;
    const previous = renderedModel.current;
    const fresh = previous ? nodes.filter((node) => !previous.byId.has(node.id) && !docksOf(model).homeOf.has(node.id)).length : nodes.length;
    const relaid = handledLayout.current !== layoutKey;
    handledLayout.current = layoutKey;
    const reshaped = !relaid && previous !== null && previous.nodes.length > 0 && fresh <= nodes.length * RESHAPE_SHARE;
    const preserveExisting =
      !relaid && (incrementalLayoutVersion !== handledLayoutVersion.current || reshaped) && previous !== null;
    handledLayoutVersion.current = incrementalLayoutVersion;
    const restoring = restoredLayoutVersion !== handledRestoredVersion.current;
    handledRestoredVersion.current = restoredLayoutVersion;
    renderedModel.current = model;
    const still = steady && previous !== null;
    const held = still && hoveredNode.current ? model.byId.get(hoveredNode.current.id) ?? null : null;
    hoveredNode.current = held;
    const heldLink = still && !held && hoveredLink.current ? linkById(model, hoveredLink.current.id) : null;
    hoveredLink.current = heldLink;
    setHover(held ? { type: 'node', node: held } : heldLink ? { type: 'link', link: heldLink } : null);
    hoverBusRef.current?.set(hoverOwner, held?.id ?? null, heldLink?.id ?? null, heldLink?.txs.map((tx) => txKey(tx.tx_hash)));

    if (nodes.length === 0) {
      simulation.current?.stop();
      simulation.current = null;
      dirty.current = true;
      return;
    }

    if (follow) {
      const scale = layout === 'timeline' ? timeScale(timelineSlots(model.links, nodes), blockUniform) : null;
      axis.current = scale;
      lanesRef.current = scale ? assignLanes(nodes, model.links, laneGap(nodes), (stamp) => scale.x(stamp), scale.maxX + 160) : null;
      const keepCamera = restoredCamera.current;
      restoredCamera.current = false;
      fitMode.current = still || preserveExisting || keepCamera ? 'off' : 'once';
      dirty.current = true;
      return;
    }

    const restoredPins = new Map<string, { fx?: number | null; fy?: number | null }>();
    if (preserveExisting && previous) {
      for (const oldNode of previous.nodes) {
        const node = model.byId.get(oldNode.id);
        if (!node) continue;
        restoredPins.set(node.id, { fx: node.fx, fy: node.fy });
        node.fx = node.x;
        node.fy = node.y;
      }
    }

    const huge = nodes.length > HUGE_GRAPH;
    const timeline = layout === 'timeline'
      ? timeScale(timelineSlots(model.links, nodes), blockUniform)
      : null;
    axis.current = timeline;
    if (timeline && !restoring) {
      for (const node of nodes) {
        if (node.fx !== undefined && node.fx !== null) continue;
        if (node.firstSeen > 0) node.x = timeline.x(node.firstSeen);
      }
    }
    const lanes = timeline
      ? assignLanes(nodes, model.links, laneGap(nodes), (stamp) => timeline.x(stamp), timeline.maxX + 160)
      : null;
    if (lanes && timeline && !restoring) {
      for (const node of nodes) {
        if (node.fy !== undefined && node.fy !== null) continue;
        const lane = lanes.get(node.id);
        node.y = lane === undefined ? node.y : lane * laneStretch.current;
        node.x = node.firstSeen > 0 ? timeline.x(node.firstSeen) : timeline.maxX + 160;
      }
    }
    lanesRef.current = lanes;
    const stepped = nodes.filter((node) => node.taintStep !== null);
    const center = stepped.length > 0
      ? stepped.reduce((sum, node) => sum + (node.taintStep ?? 0), 0) / stepped.length
      : 0;
    const column = (node: GraphNode) => ((node.taintStep ?? 0) - center) * TAINT_STEP_GAP;
    const zoned = !timeline && networks ? zoneColumns(model, networks) : null;
    if (zoned && relaid && !restoring) {
      for (const node of nodes) {
        if (node.fx !== undefined && node.fx !== null) continue;
        node.x = zoned.x(node) + (node.x % 120);
      }
    }
    const xForce = zoned
      ? forceX<GraphNode>(zoned.x).strength(0.6)
      : timeline
      ? forceX<GraphNode>((node) => (node.firstSeen > 0 ? timeline.x(node.firstSeen) : timeline.maxX + 160)).strength(0.9)
      : model.taint && stepped.length > 0
        ? forceX<GraphNode>((node) => (node.taintStep === null ? 0 : column(node)))
          .strength((node) => (node.taintStep === null ? 0.035 : 0.3))
        : forceX(0).strength(0.035);
    const docks = lanes || zoned ? null : docksOf(model);
    const reach = new Map(docks?.byHome.map((dock) => [dock.home.id, dockReach(dock)] as const));
    const roomOf = (node: GraphNode) => reach.get(node.id) ?? node.r;
    const free = docks ? nodes.filter((node) => !docks.homeOf.has(node.id)) : nodes;
    const pulls = docks && docks.homeOf.size > 0
      ? model.links.filter((link) => !docks.links.has(link.id)).map((link) => {
        const source = docks.homeOf.get(link.source.id) ?? link.source;
        const target = docks.homeOf.get(link.target.id) ?? link.target;
        return source === link.source && target === link.target ? link : { ...link, source, target };
      })
      : model.links;
    const sim = forceSimulation<GraphNode, GraphLink>(free)
      .force('x', xForce)
      .force('y', lanes ? forceY<GraphNode>((node) => (lanes.get(node.id) ?? 0) * laneStretch.current).strength(1) : forceY(0).strength(0.035));
    if (!lanes) {
      const spring = forceLink<GraphNode, GraphLink>(pulls).distance(
        (link) => 46 + roomOf(link.source) + roomOf(link.target) + 26 / (1 + link.count),
      );
      if (zoned && networks) {
        const usual = spring.strength();
        spring.strength((link, index, all) => (networks.of.get(link.source.id) === networks.of.get(link.target.id) ? usual(link, index, all) : 0.02));
      }
      sim
        .force('link', spring)
        .force(
          'charge',
          forceManyBody<GraphNode>()
            .strength((node) => -110 - roomOf(node) * 14)
            .distanceMax(1200)
            .theta(huge ? 1.3 : 0.9),
        )
        .force('collide', forceCollide<GraphNode>((node) => roomOf(node) + 7).iterations(huge ? 1 : 2));
    }
    if (zoned) sim.force('zones', zoned.hold);
    sim
      .velocityDecay(0.42)
      .alphaDecay(0.045)
      .alphaMin(0.01);

    sim.stop();
    if (still || restoring || (reshaped && fresh === 0)) sim.alpha(0);
    else if (reshaped) sim.alpha(0.3);
    const budget = still || restoring || (reshaped && fresh === 0) ? 0 : reshaped ? RESHAPE_TICKS : preserveExisting
      ? nodes.length > 1200
        ? 45
        : nodes.length > 400
          ? 75
          : 110
      : nodes.length > 1200
        ? 90
        : nodes.length > 400
          ? 170
          : 320;
    for (let i = 0; i < budget && sim.alpha() > sim.alphaMin(); i += 1) sim.tick();

    for (const [id, pin] of restoredPins) {
      const node = model.byId.get(id);
      if (!node) continue;
      node.fx = pin.fx;
      node.fy = pin.fy;
    }

    if (docks) placeDocked(model);
    simulation.current = sim;
    sim.on('tick', () => {
      if (lanes && timeline) {
        for (const node of nodes) {
          if (node.fx !== undefined && node.fx !== null) continue;
          if (node.fy !== undefined && node.fy !== null) continue;
          node.x = node.firstSeen > 0 ? timeline.x(node.firstSeen) : timeline.maxX + 160;
          const lane = lanes.get(node.id);
          node.y = lane === undefined ? node.y : lane * laneStretch.current;
          node.vx = 0;
          node.vy = 0;
        }
      }
      if (docks) placeDocked(model);
      announceMove(model);
      dirty.current = true;
    });
    announceMove(model, laneStretch.current);

    const keepCamera = restoredCamera.current && nodes.length > 0;
    if (keepCamera) restoredCamera.current = false;
    fitMode.current = still || preserveExisting || keepCamera ? 'off' : 'once';
    dirty.current = true;

    return () => {
      sim.on('tick', null);
      sim.stop();
    };
  }, [incrementalLayoutVersion, restoredLayoutVersion, model, layout, layoutKey, follow]);

  useEffect(() => {
    const sim = simulation.current;
    if (!sim) return;
    if (frozen) sim.stop();
    dirty.current = true;
  }, [frozen, model]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;
    const snapshot = document.createElement('canvas');

    const apply = () => {
      const rect = container.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      canvas.style.width = '100%';
      canvas.style.height = '100%';
      size.current = { width: rect.width, height: rect.height, dpr };
      dirty.current = true;
      if (rect.width === 0 || rect.height === 0) {
        if (hoveredNode.current || hoveredLink.current) {
          hoveredNode.current = null;
          hoveredLink.current = null;
          setHover(null);
          hoverBusRef.current?.set(hoverOwner, null, null);
        }
        return;
      }
      const pixelWidth = Math.max(1, Math.round(rect.width * dpr));
      const pixelHeight = Math.max(1, Math.round(rect.height * dpr));
      if (canvas.width === pixelWidth && canvas.height === pixelHeight) return;

      // Resizing a canvas clears it immediately. Preserve the current pixels
      // at their exact size so a ResizeObserver paint between this callback
      // and the render loop never flashes blank or rubber-stretches the graph.
      snapshot.width = canvas.width;
      snapshot.height = canvas.height;
      snapshot.getContext('2d')?.drawImage(canvas, 0, 0);
      canvas.width = pixelWidth;
      canvas.height = pixelHeight;
      const resized = canvas.getContext('2d');
      if (resized) {
        resized.fillStyle = live.current.palette.plane;
        resized.fillRect(0, 0, pixelWidth, pixelHeight);
        resized.drawImage(snapshot, 0, 0);
      }
      dirty.current = true;
    };

    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(container);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (selectedAnnotationIds.size === 0) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target?.isContentEditable) return;
      if (event.key === 'Escape') setSelectedAnnotationIds(new Set());
      if (event.key === 'Delete' || event.key === 'Backspace') {
        event.preventDefault();
        onAnnotationsChange(live.current.annotations.filter((item) => !selectedAnnotationIds.has(item.id)));
        setSelectedAnnotationIds(new Set());
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onAnnotationsChange, selectedAnnotationIds]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (!canvas || !ctx) return;

    let lastFlowFrame = 0;
    let frame = requestAnimationFrame(function render(time: number) {
      frame = requestAnimationFrame(render);
      const { width, height, dpr } = size.current;
      if (width === 0 || height === 0) return;

      const state = live.current;
      const placed = sharedOf(state.model);
      if (placed.moves !== seenMoves.current) {
        seenMoves.current = placed.moves;
        laneStretch.current = placed.stretch;
        dirty.current = true;
      }
      const shared = hoverBusRef.current?.get();
      const foreign = shared && shared.owner !== hoverOwner ? shared : null;
      const focusOf = (id: string | null | undefined): string[] => {
        if (!id) return [];
        if (state.model.byId.has(id)) return [id];
        return (resolveFocusRef.current?.(id) ?? []).filter((candidate) => state.model.byId.has(candidate));
      };
      const hoverIds = hoveredNode.current ? [hoveredNode.current.id] : focusOf(foreign?.node);
      const hoverNodeId = hoverIds[0] ?? null;
      const hoverLink = hoveredLink.current ?? (!hoverNodeId && foreign?.link ? linkById(state.model, foreign.link) ?? linkByTx(state.model, foreign.txs) : null);
      const activeIds = hoverIds.length > 0 ? hoverIds : focusOf(state.selectedId);
      const active = activeIds.length === 1 ? activeIds[0] : null;

      if (fitMode.current === 'once' && state.model.nodes.length > 0) {
        const settled = ease(transform.current, fitTarget(state.model, size.current));
        dirty.current = true;
        if (settled) fitMode.current = 'off';
      }

      let sets = retained.current;
      if (activeIds.length > 0 || hoverLink) {
        const nodeIds = new Set<string>();
        const linkIds = new Set<string>();
        for (const id of activeIds) {
          nodeIds.add(id);
          for (const neighbor of state.model.neighbors.get(id) ?? []) nodeIds.add(neighbor);
          for (const link of state.model.linksByNode.get(id) ?? []) linkIds.add(link.id);
        }
        if (hoverLink && !hoverNodeId) {
          linkIds.add(hoverLink.id);
          for (const end of [hoverLink.source.id, hoverLink.target.id]) {
            nodeIds.add(end);
            for (const neighbor of state.model.neighbors.get(end) ?? []) nodeIds.add(neighbor);
            for (const link of state.model.linksByNode.get(end) ?? []) linkIds.add(link.id);
          }
          for (const id of state.selectedIds) nodeIds.add(id);
          for (const link of state.model.links) {
            if (!state.selectedLinkIds.has(link.id)) continue;
            linkIds.add(link.id);
            nodeIds.add(link.source.id);
            nodeIds.add(link.target.id);
          }
        }
        sets = { nodes: nodeIds, links: linkIds };
        retained.current = sets;
      }

      const target = activeIds.length > 0 || hoverLink ? 1 : 0;
      const before = focusMix.current;
      focusMix.current += (target - focusMix.current) * 0.22;
      if (Math.abs(target - focusMix.current) < 0.004) focusMix.current = target;
      const fading = focusMix.current !== before;
      if (focusMix.current === 0) {
        sets = null;
        retained.current = null;
      }

      const flowing = state.showFlow && !!sets && sets.links.size > 0;
      if (!dirty.current && !fading && !flowing) return;
      if (!dirty.current && !fading && state.model.links.length > HUGE_GRAPH && time - lastFlowFrame < FLOW_FRAME_MS) return;
      lastFlowFrame = time;
      dirty.current = false;

      const litGroups = new Set(hoveredZone.current);
      if (hoverNodeId) {
        for (const group of state.sceneGroups) if (group.nodes.some((node) => node.id === hoverNodeId)) litGroups.add(group.id);
      }
      drawScene(ctx, {
        litGroups,
        model: state.model,
        palette: state.palette,
        transform: transform.current,
        width,
        height,
        dpr,
        activeId: active,
        selectedId: state.selectedId,
        selectedIds: state.selectedIds,
        selectedLinkIds: state.selectedLinkIds,
        marked: state.marked,
        nodeColors: state.nodeColors,
        nodeLabels: state.nodeLabels,
        highlightNodes: sets ? sets.nodes : null,
        highlightLinks: sets ? sets.links : null,
        searchMatches: state.searchMatches,
        deanon: state.deanon,
        bridges: state.bridges,
        bridgeLinks: state.bridgeLinks,
        focusMix: focusMix.current,
        labelMode: state.labelMode,
        time,
        showGrid: state.showGrid,
        showFlow: state.showFlow,
        blockStripes: state.blockStripes,
        blockNumbers: state.blockNumbers,
        blockFull: state.blockFull,
        groups: state.sceneGroups,
        networks: state.networks,
        fade: state.fade,
        showTransfers: state.showTransfers,
        entityLinks: hoveredEntityLink.current ? state.sceneEntityLinks.map((link) => (link.id === hoveredEntityLink.current ? { ...link, lit: true } : link)) : state.sceneEntityLinks,
        timeAxis: axis.current,
        // The canvas owns the background so drawGrid uses the exact same
        // world transform as nodes and links rather than a screen-fixed CSS pattern.
        transparentBackground: false,
      });
      const resolved = resolveAnnotations(state.annotations, state.model);
      const editing = draftAnnotation.current?.id;
      const renderedAnnotations = (groupPreview.current
        ? resolved.map((item) => groupPreview.current?.find((preview) => preview.id === item.id) ?? item)
        : resolved
      ).filter((item) => item.id !== editing);
      drawAnnotations(ctx, renderedAnnotations, transform.current, dpr, state.palette.focus);
      if (draftAnnotation.current) {
        drawAnnotations(ctx, [draftAnnotation.current], transform.current, dpr, state.palette.focus);
        drawBindHints(ctx, draftAnnotation.current, state.model, transform.current, dpr, state.palette.focus, layoutRef.current === 'timeline' ? axis.current : null);
      }
      for (const selected of renderedAnnotations.filter((item) => state.selectedAnnotationIds.has(item.id))) drawAnnotationSelection(ctx, selected, transform.current, dpr, selected.color ?? state.palette.focus, boundNodes(selected, state.model));
      if (lasso.current && lasso.current.length > 1) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.beginPath();
        lasso.current.forEach((point, index) => (index === 0 ? ctx.moveTo(point.x, point.y) : ctx.lineTo(point.x, point.y)));
        ctx.closePath();
        ctx.fillStyle = state.palette.focus;
        ctx.globalAlpha = 0.12;
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.strokeStyle = state.palette.focus;
        ctx.lineWidth = 1;
        ctx.setLineDash([4, 3]);
        ctx.stroke();
        ctx.setLineDash([]);
      }
      if (connecting.current) {
        const { from, x, y, over } = connecting.current;
        const t = transform.current;
        const sx = from.x * t.k + t.x;
        const sy = from.y * t.k + t.y;
        const ex = over ? over.x * t.k + t.x : x;
        const ey = over ? over.y * t.k + t.y : y;
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.strokeStyle = state.palette.focus;
        ctx.fillStyle = state.palette.focus;
        ctx.lineWidth = 2;
        ctx.setLineDash(over ? [] : [6, 4]);
        ctx.beginPath();
        ctx.moveTo(sx, sy);
        ctx.lineTo(ex, ey);
        ctx.stroke();
        ctx.setLineDash([]);
        const angle = Math.atan2(ey - sy, ex - sx);
        const tip = over ? Math.max(over.r * t.k, 6) + 2 : 0;
        const ax = ex - Math.cos(angle) * tip;
        const ay = ey - Math.sin(angle) * tip;
        ctx.beginPath();
        ctx.moveTo(ax, ay);
        ctx.lineTo(ax - Math.cos(angle - 0.45) * 11, ay - Math.sin(angle - 0.45) * 11);
        ctx.lineTo(ax - Math.cos(angle + 0.45) * 11, ay - Math.sin(angle + 0.45) * 11);
        ctx.closePath();
        ctx.fill();
        if (over) {
          ctx.beginPath();
          ctx.arc(ex, ey, Math.max(over.r * t.k, 6) + 4, 0, Math.PI * 2);
          ctx.stroke();
        }
      }
      if (marquee.current) {
        const box = marquee.current;
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.fillStyle = state.palette.focus;
        ctx.globalAlpha = 0.12;
        ctx.fillRect(box.x, box.y, box.width, box.height);
        ctx.globalAlpha = 1;
        ctx.strokeStyle = state.palette.focus;
        ctx.lineWidth = 1;
        ctx.setLineDash([4, 3]);
        ctx.strokeRect(box.x + 0.5, box.y + 0.5, box.width, box.height);
        ctx.setLineDash([]);
      }
    });

    return () => cancelAnimationFrame(frame);
  }, [frozen]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    let downAt: { x: number; y: number } | null = null;
    let dragNodes: GraphNode[] | null = null;
    let pressed: GraphNode | null = null;
    let dragOrigin: { x: number; y: number } | null = null;
    let dragPositions: Array<{ node: GraphNode; x: number; y: number }> = [];
    let dragBefore = new Map<string, NodePlace>();
    let panning = false;
    let selecting = false;
    let lassoPoints: Array<{ x: number; y: number }> | null = null;
    let selectionStart: { x: number; y: number } | null = null;
    let selectionRect: { x: number; y: number; width: number; height: number } | null = null;
    let annotationEdit: { original: Annotation; mode: 'move' | 'resize'; origin: { x: number; y: number } } | null = null;
    const bindFinder = (target: { x: number; y: number }) =>
      findNodeAt(live.current.model, target, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
    let groupEdit: { originals: Annotation[]; origin: { x: number; y: number }; bounds: ReturnType<typeof annotationsGeometryBounds>; handle?: 'nw' | 'ne' | 'sw' | 'se' } | null = null;
    let moved = 0;
    const current = (node: GraphNode) => live.current.model.byId.get(node.id) ?? node;

    const localPoint = (event: PointerEvent | WheelEvent) => {
      const rect = canvas.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    };

    const entityLinkAt = (world: { x: number; y: number }, part: 'label' | 'line') => (selectEntityLink.current ? findEntityLinkAt(live.current.sceneEntityLinks, world, transform.current.k, part) : null);

    const placeTooltip = (point: { x: number; y: number }) => {
      tooltipAt.current = point;
      const tip = tooltipRef.current;
      if (!tip) return;
      const { width, height } = size.current;
      const flipX = point.x > width - tip.offsetWidth - 28;
      const flipY = point.y > height - tip.offsetHeight - 28;
      const x = Math.max(4, flipX ? point.x - tip.offsetWidth - 16 : point.x + 16);
      const y = Math.max(4, flipY ? Math.min(point.y - tip.offsetHeight - 16, height - tip.offsetHeight - 4) : point.y + 16);
      tip.style.transform = `translate3d(${Math.round(x)}px, ${Math.round(y)}px, 0)`;
    };
    placeTip.current = placeTooltip;

    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      fitMode.current = 'off';
      const point = localPoint(event);
      const t = transform.current;
      const lanes = lanesRef.current;
      if (event.shiftKey && lanes && layoutRef.current === 'timeline') {
        const delta = event.deltaY !== 0 ? event.deltaY : event.deltaX;
        const stretch = clamp(laneStretch.current * Math.exp(-delta * (event.deltaMode === 1 ? 0.05 : 0.0016)), 0.1, 10);
        const ratio = stretch / laneStretch.current;
        const worldY = (point.y - t.y) / t.k;
        t.y = point.y - worldY * ratio * t.k;
        laneStretch.current = stretch;
        for (const node of live.current.model.nodes) {
          if (node.fx !== undefined && node.fx !== null) continue;
          if (node.fy !== undefined && node.fy !== null) continue;
          const lane = lanes.get(node.id);
          if (lane !== undefined) node.y = lane * stretch;
        }
        announceMove(live.current.model, stretch);
        dirty.current = true;
        return;
      }
      const factor = Math.exp(-event.deltaY * (event.deltaMode === 1 ? 0.05 : 0.0016));
      const k = clamp(t.k * factor, MIN_ZOOM, MAX_ZOOM);

      t.x = point.x - ((point.x - t.x) / t.k) * k;
      t.y = point.y - ((point.y - t.y) / t.k) * k;
      t.k = k;
      dirty.current = true;
    };

    const onPointerDown = (event: PointerEvent) => {
      if (event.button !== 0 && event.button !== 1 && event.button !== 2) return;
      fitMode.current = 'off';
      canvas.setPointerCapture(event.pointerId);
      const point = localPoint(event);
      downAt = point;
      moved = 0;

      const world = toWorld(transform.current, point.x, point.y);
      if (event.button === 0 && live.current.annotationTool === 'select') {
        const resolvedNow = resolveAnnotations(live.current.annotations, live.current.model);
        const selectedGroup = resolvedNow.filter((item) => live.current.selectedAnnotationIds.has(item.id));
        if (selectedGroup.length > 1) {
          const bounds = annotationsGeometryBounds(selectedGroup, transform.current);
          const corners = { nw: [bounds.minX, bounds.minY], ne: [bounds.maxX, bounds.minY], sw: [bounds.minX, bounds.maxY], se: [bounds.maxX, bounds.maxY] } as const;
          const handle = (Object.entries(corners) as Array<['nw' | 'ne' | 'sw' | 'se', readonly [number, number]]>)
            .find(([, corner]) => Math.abs(point.x - (corner[0] * transform.current.k + transform.current.x)) <= 18 && Math.abs(point.y - (corner[1] * transform.current.k + transform.current.y)) <= 18)?.[0];
          if (handle) { groupEdit = { originals: selectedGroup, origin: world, bounds, handle }; canvas.style.cursor = 'nwse-resize'; return; }
        }
        const selected = live.current.selectedAnnotationIds.size === 1
          ? resolvedNow.find((item) => live.current.selectedAnnotationIds.has(item.id))
          : null;
        if (selected) {
          const box = annotationBounds(selected, transform.current);
          const handleX = box.maxX * transform.current.k + transform.current.x;
          const handleY = box.maxY * transform.current.k + transform.current.y;
          // This matches the actual rendered handle, independent of zoom.
          if (Math.abs(point.x - handleX) <= 18 && Math.abs(point.y - handleY) <= 18) {
            annotationEdit = { original: selected, mode: 'resize', origin: world };
            canvas.style.cursor = 'nwse-resize';
            return;
          }
        }
        const hit = [...resolvedNow].reverse().find((item) => annotationHit(item, world, transform.current.k));
        if (hit) {
          const group = resolvedNow.filter((item) => live.current.selectedAnnotationIds.has(item.id));
          if (group.length > 1 && live.current.selectedAnnotationIds.has(hit.id) && !event.shiftKey) {
            groupEdit = { originals: group, origin: world, bounds: annotationsGeometryBounds(group, transform.current) };
            canvas.style.cursor = 'move';
            return;
          }
          setSelectedAnnotationIds((current) => {
            if (!event.shiftKey) return new Set([hit.id]);
            const next = new Set(current);
            if (next.has(hit.id)) next.delete(hit.id); else next.add(hit.id);
            return next;
          });
          const box = annotationBounds(hit, transform.current);
          const handle = 20 / transform.current.k;
          const mode = Math.abs(world.x - box.maxX) <= handle && Math.abs(world.y - box.maxY) <= handle ? 'resize' : 'move';
          annotationEdit = { original: hit, mode, origin: world };
          canvas.style.cursor = mode === 'resize' ? 'nwse-resize' : 'move';
          return;
        }
        if (!event.shiftKey) setSelectedAnnotationIds(new Set());
      }
      if (event.button === 0 && live.current.annotationTool !== 'select') {
        const kind = live.current.annotationTool as AnnotationKind;
        draftAnnotation.current = { id: crypto.randomUUID(), kind, x: world.x, y: world.y, x2: world.x, y2: world.y, points: kind === 'pencil' ? [{ x: world.x, y: world.y }] : undefined, seed: newSeed(), ...live.current.annotationStyle };
        canvas.style.cursor = 'crosshair';
        return;
      }
      const node =
        event.button === 0 ? findNodeAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null) : null;
      const linker = connectRef.current;
      if (node && linker.onConnect && (linker.connectMode || event.altKey)) {
        connecting.current = { from: node, x: point.x, y: point.y, over: null };
        canvas.style.cursor = 'crosshair';
        dirty.current = true;
        return;
      }
      if (node) {
        probeRef.current?.(node.id, null, transform.current.k, true);
        const selected = live.current.selectedIds.has(node.id);
        pressed = node;
        const homes = layoutRef.current === 'timeline' ? null : docksOf(live.current.model).homeOf;
        const base = [...new Set((selected
          ? live.current.model.nodes.filter((candidate) => live.current.selectedIds.has(candidate.id))
          : [node]).map((candidate) => homes?.get(candidate.id) ?? candidate))];
        if (event.shiftKey) {
          const members = new Set(base.map((candidate) => candidate.id));
          const extra: GraphNode[] = [];
          for (const id of live.current.model.neighbors.get(node.id) ?? []) {
            const neighbor = live.current.model.byId.get(id);
            if (neighbor && !members.has(id)) extra.push(neighbor);
          }
          dragNodes = [...base, ...extra];
        } else if (event.ctrlKey || event.metaKey) {
          const members = new Set(base.map((candidate) => candidate.id));
          const extra: GraphNode[] = [];
          for (const id of live.current.model.neighbors.get(node.id) ?? []) {
            const neighbor = live.current.model.byId.get(id);
            if (!neighbor || members.has(id)) continue;
            const links = live.current.model.neighbors.get(id);
            if (!links || [...links].every((other) => other === node.id)) extra.push(neighbor);
          }
          dragNodes = [...base, ...extra];
        } else {
          dragNodes = base;
        }
        dragOrigin = world;
        dragPositions = dragNodes.map((candidate) => ({ node: candidate, x: candidate.x, y: candidate.y }));
        dragBefore = new Map(dragNodes.map((candidate) => [candidate.id, placeOf(candidate)]));
        simulation.current?.stop();
        for (const candidate of dragNodes) {
          candidate.fx = candidate.x;
          candidate.fy = candidate.y;
        }
        canvas.style.cursor = 'grabbing';
      } else if (event.button === 2) {
        selecting = true;
        selectionStart = point;
        selectionRect = { x: point.x, y: point.y, width: 0, height: 0 };
        lassoPoints = event.shiftKey ? [point] : null;
        lasso.current = lassoPoints;
        marquee.current = lassoPoints ? null : selectionRect;
        canvas.style.cursor = 'crosshair';
      } else {
        panning = true;
        canvas.style.cursor = 'grabbing';
      }
    };

    const onPointerMove = (event: PointerEvent) => {
      const point = localPoint(event);

      if (groupEdit) {
        const world = toWorld(transform.current, point.x, point.y);
        const dx = world.x - groupEdit.origin.x; const dy = world.y - groupEdit.origin.y;
        if (!groupEdit.handle) {
          groupPreview.current = groupEdit.originals.map((item) => ({ ...item, x: item.x + dx, y: item.y + dy, x2: item.x2 + dx, y2: item.y2 + dy, points: item.points?.map((value) => ({ x: value.x + dx, y: value.y + dy })) }));
        } else {
          const { bounds, handle } = groupEdit;
          const anchorX = handle.includes('w') ? bounds.maxX : bounds.minX;
          const anchorY = handle.includes('n') ? bounds.maxY : bounds.minY;
          const baseX = handle.includes('w') ? bounds.minX : bounds.maxX;
          const baseY = handle.includes('n') ? bounds.minY : bounds.maxY;
          const scaleX = Math.max(Math.abs((world.x - anchorX) / (baseX - anchorX)), .04);
          const scaleY = Math.max(Math.abs((world.y - anchorY) / (baseY - anchorY)), .04);
          const scale = (x: number, y: number) => ({ x: anchorX + (x - anchorX) * scaleX, y: anchorY + (y - anchorY) * scaleY });
          groupPreview.current = groupEdit.originals.map((item) => { const a = scale(item.x, item.y); const b = scale(item.x2, item.y2); return { ...item, x: a.x, y: a.y, x2: b.x, y2: b.y, points: item.points?.map((value) => scale(value.x, value.y)) }; });
        }
        dirty.current = true;
        return;
      }

      if (annotationEdit) {
        const world = toWorld(transform.current, point.x, point.y);
        const { original, origin, mode } = annotationEdit;
        const dx = world.x - origin.x; const dy = world.y - origin.y;
        const next: Annotation = mode === 'move'
          ? { ...original, x: original.x + dx, y: original.y + dy, x2: original.x2 + dx, y2: original.y2 + dy, points: original.points?.map((item) => ({ x: item.x + dx, y: item.y + dy })) }
          : (() => {
              const geometry = annotationGeometryBounds(original, transform.current);
              const frame = annotationBounds(original, transform.current);
              const width = Math.max(geometry.maxX - geometry.minX, 1 / transform.current.k);
              const height = Math.max(geometry.maxY - geometry.minY, 1 / transform.current.k);
              const targetX = world.x - (frame.maxX - geometry.maxX);
              const targetY = world.y - (frame.maxY - geometry.maxY);
              const scaleX = Math.max((targetX - geometry.minX) / width, 0.04);
              const scaleY = Math.max((targetY - geometry.minY) / height, 0.04);
              const scalePoint = (x: number, y: number) => ({
                x: geometry.minX + (x - geometry.minX) * scaleX,
                y: geometry.minY + (y - geometry.minY) * scaleY,
              });
              const start = scalePoint(original.x, original.y);
              const end = scalePoint(original.x2, original.y2);
              return {
                ...original,
                x: start.x,
                y: start.y,
                x2: end.x,
                y2: end.y,
                points: original.points?.map((item) => scalePoint(item.x, item.y)),
              };
            })();
        draftAnnotation.current = next;
        dirty.current = true;
        return;
      }

      if (draftAnnotation.current) {
        const drawing = draftAnnotation.current;
        const world = toWorld(transform.current, point.x, point.y);
        drawing.x2 = world.x;
        drawing.y2 = world.y;
        if (drawing.kind === 'pencil') drawing.points?.push(world);
        dirty.current = true;
        return;
      }

      if (connecting.current) {
        const world = toWorld(transform.current, point.x, point.y);
        const over = findNodeAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
        connecting.current = { ...connecting.current, x: point.x, y: point.y, over: over && over !== connecting.current.from ? over : null };
        moved += Math.abs(event.movementX) + Math.abs(event.movementY);
        dirty.current = true;
        return;
      }

      if (dragNodes && dragOrigin) {
        const world = toWorld(transform.current, point.x, point.y);
        const dx = layoutRef.current === 'timeline' ? 0 : world.x - dragOrigin.x;
        const dy = world.y - dragOrigin.y;
        for (const position of dragPositions) {
          const node = current(position.node);
          node.fx = position.x + dx;
          node.fy = position.y + dy;
          node.x = position.x + dx;
          node.y = position.y + dy;
          node.vx = 0;
          node.vy = 0;
        }
        if (layoutRef.current !== 'timeline') placeDocked(live.current.model);
        announceMove(live.current.model);
        moved += Math.abs(event.movementX) + Math.abs(event.movementY);
        placeTooltip(point);
        dirty.current = true;
        return;
      }

      if (selecting && lassoPoints) {
        const last = lassoPoints[lassoPoints.length - 1];
        if (Math.hypot(point.x - last.x, point.y - last.y) >= 3) {
          lassoPoints = [...lassoPoints, point];
          lasso.current = lassoPoints;
        }
        moved += Math.abs(event.movementX) + Math.abs(event.movementY);
        dirty.current = true;
        return;
      }

      if (selecting && selectionStart) {
        selectionRect = {
          x: Math.min(selectionStart.x, point.x),
          y: Math.min(selectionStart.y, point.y),
          width: Math.abs(point.x - selectionStart.x),
          height: Math.abs(point.y - selectionStart.y),
        };
        marquee.current = selectionRect;
        moved += Math.abs(event.movementX) + Math.abs(event.movementY);
        dirty.current = true;
        return;
      }

      if (panning) {
        transform.current.x += event.movementX;
        transform.current.y += event.movementY;
        moved += Math.abs(event.movementX) + Math.abs(event.movementY);
        dirty.current = true;
        return;
      }

      const world = toWorld(transform.current, point.x, point.y);
      const selectedAnnotation = live.current.selectedAnnotationIds.size === 1
        ? resolveAnnotations(live.current.annotations, live.current.model).find((item) => live.current.selectedAnnotationIds.has(item.id))
        : null;
      if (selectedAnnotation) {
        const box = annotationBounds(selectedAnnotation, transform.current);
        const handle = 20 / transform.current.k;
        if (Math.abs(world.x - box.maxX) <= handle && Math.abs(world.y - box.maxY) <= handle) {
          canvas.style.cursor = 'nwse-resize';
          return;
        }
        if (world.x >= box.minX && world.x <= box.maxX && world.y >= box.minY && world.y <= box.maxY) {
          canvas.style.cursor = 'move';
          return;
        }
      }
      const node = findNodeAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
      const named = node ? null : entityLinkAt(world, 'label');
      const link = node || named || !live.current.showTransfers ? null : findLinkAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
      const bond = node || link ? null : named ?? entityLinkAt(world, 'line');
      const bondChanged = (bond?.id ?? null) !== hoveredEntityLink.current;
      if (bondChanged) {
        hoveredEntityLink.current = bond?.id ?? null;
        dirty.current = true;
      }
      placeTooltip(point);
      const zone = node ? [] : groupsAt(live.current.model, world);
      if (zone.join() !== hoveredZone.current.join()) {
        hoveredZone.current = zone;
        dirty.current = true;
      }
      probeRef.current?.(node?.id ?? null, world, transform.current.k);

      if (node === hoveredNode.current && link === hoveredLink.current && !bondChanged) return;
      hoveredNode.current = node;
      hoveredLink.current = link;
      hoverBusRef.current?.set(hoverOwner, node?.id ?? null, link?.id ?? null, link?.txs.map((tx) => txKey(tx.tx_hash)));
      dirty.current = true;
      canvas.style.cursor = node || bond ? 'pointer' : link ? 'crosshair' : 'default';
      setHover(node ? { type: 'node', node } : link ? { type: 'link', link } : null);
    };

    const onPointerUp = (event: PointerEvent) => {
      canvas.releasePointerCapture?.(event.pointerId);
      const wasClick = moved < CLICK_SLOP;

      if (groupEdit) {
        const preview = groupPreview.current;
        if (preview) onAnnotationsChange(live.current.annotations.map((item) => {
          const moved = preview.find((candidate) => candidate.id === item.id);
          return moved ? bindAnnotation(moved, bindFinder, false) : item;
        }));
        groupPreview.current = null;
        groupEdit = null;
        dirty.current = true;
        return;
      }

      if (annotationEdit) {
        const edited = draftAnnotation.current;
        if (edited) onAnnotationsChange(live.current.annotations.map((item) => item.id === edited.id ? bindAnnotation(edited, bindFinder, false) : item));
        draftAnnotation.current = null;
        annotationEdit = null;
        dirty.current = true;
        return;
      }

      if (draftAnnotation.current) {
        const finished = draftAnnotation.current;
        draftAnnotation.current = null;
        if (finished.kind === 'text') {
          setTextEditor({ x: finished.x, y: finished.y });
          window.requestAnimationFrame(() => textInputRef.current?.focus({ preventScroll: true }));
          dirty.current = true;
          return;
        }
        onAnnotationsChange([...live.current.annotations, bindAnnotation(finished, bindFinder, true)]);
        dirty.current = true;
        return;
      }

      if (connecting.current) {
        const { from, over } = connecting.current;
        connecting.current = null;
        downAt = null;
        canvas.style.cursor = hoveredNode.current ? 'pointer' : 'default';
        dirty.current = true;
        if (over) connectRef.current.onConnect?.(from.id, over.id);
        else if (wasClick) onSelect(from.id, connectRef.current.connectMode ? modeOf(event) : 'toggle');
        return;
      }

      if (dragNodes) {
        if (wasClick) {
          for (const node of dragNodes.map(current)) {
            const before = dragBefore.get(node.id);
            if (before) Object.assign(node, before);
          }
          if (layoutRef.current !== 'timeline') placeDocked(live.current.model);
          announceMove(live.current.model);
          onSelect((pressed ?? dragNodes[0]).id, modeOf(event));
        } else {
          movedRef.current?.(dragBefore, new Map(dragNodes.map((node) => [node.id, placeOf(current(node))])));
        }
        dragNodes = null;
        pressed = null;
        dragOrigin = null;
        dragPositions = [];
      } else if (selecting) {
        if (wasClick) {
          onSelect(null);
        } else if (lassoPoints) {
          const polygon = lassoPoints.map((item) => toWorld(transform.current, item.x, item.y));
          const inside = (x: number, y: number) => {
            let hit = false;
            for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
              const a = polygon[i];
              const b = polygon[j];
              if (a.y > y !== b.y > y && x < ((b.x - a.x) * (y - a.y)) / (b.y - a.y) + a.x) hit = !hit;
            }
            return hit;
          };
          const ids = new Set(live.current.model.nodes.filter((node) => inside(node.x, node.y)).map((node) => node.id));
          onSelectMany(ids, event.altKey ? 'remove' : 'add');
        } else if (selectionRect) {
          const start = toWorld(transform.current, selectionRect.x, selectionRect.y);
          const end = toWorld(transform.current, selectionRect.x + selectionRect.width, selectionRect.y + selectionRect.height);
          const annotationIds = new Set(
            resolveAnnotations(live.current.annotations, live.current.model)
              .filter((item) => {
                const box = annotationBounds(item, transform.current);
                return box.minX >= start.x && box.maxX <= end.x && box.minY >= start.y && box.maxY <= end.y;
              })
              .map((item) => item.id),
          );
          if (annotationIds.size > 0) {
            setSelectedAnnotationIds(annotationIds);
            selecting = false;
            selectionStart = null;
            selectionRect = null;
            marquee.current = null;
            panning = false;
            downAt = null;
            canvas.style.cursor = 'default';
            dirty.current = true;
            return;
          }
          const ids = new Set(
            live.current.model.nodes
              .filter((node) => node.x >= start.x && node.x <= end.x && node.y >= start.y && node.y <= end.y)
              .map((node) => node.id),
          );
          onSelectMany(ids, marqueeModeOf(event));
        }
        selecting = false;
        selectionStart = null;
        selectionRect = null;
        lassoPoints = null;
        lasso.current = null;
        marquee.current = null;
      } else if (wasClick && downAt) {
        const world = toWorld(transform.current, downAt.x, downAt.y);
        const named = entityLinkAt(world, 'label');
        const link = !named && live.current.showTransfers ? findLinkAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null) : null;
        const bond = link ? null : named ?? entityLinkAt(world, 'line');
        const mode = modeOf(event);
        if (bond) selectEntityLink.current?.(bond.id);
        else if (link) onSelectLink(link.id, mode);
        else if (mode === 'replace') onSelectLink(null);
      }

      panning = false;
      downAt = null;
      canvas.style.cursor = hoveredNode.current ? 'pointer' : 'default';
      dirty.current = true;
    };

    const onDoubleClick = (event: MouseEvent) => {
      const rect = canvas.getBoundingClientRect();
      const world = toWorld(transform.current, event.clientX - rect.left, event.clientY - rect.top);
      const node = findNodeAt(live.current.model, world, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
      if (!node) return;
      node.fx = null;
      node.fy = null;
      dirty.current = true;
    };

    const onPointerLeave = () => {
      if (hoveredEntityLink.current) {
        hoveredEntityLink.current = null;
        dirty.current = true;
      }
      if (hoveredZone.current.length > 0) {
        hoveredZone.current = [];
        dirty.current = true;
      }
      probeRef.current?.(null, null, transform.current.k);
      if (!hoveredNode.current && !hoveredLink.current) return;
      hoveredNode.current = null;
      hoveredLink.current = null;
      hoverBusRef.current?.set(hoverOwner, null, null);
      setHover(null);
      dirty.current = true;
    };

    const onContextMenu = (event: MouseEvent) => event.preventDefault();

    canvas.addEventListener('wheel', onWheel, { passive: false });
    canvas.addEventListener('contextmenu', onContextMenu);
    canvas.addEventListener('pointerdown', onPointerDown);
    canvas.addEventListener('pointermove', onPointerMove);
    canvas.addEventListener('pointerup', onPointerUp);
    canvas.addEventListener('pointercancel', onPointerUp);
    canvas.addEventListener('pointerleave', onPointerLeave);
    canvas.addEventListener('dblclick', onDoubleClick);
    return () => {
      canvas.removeEventListener('wheel', onWheel);
      canvas.removeEventListener('contextmenu', onContextMenu);
      canvas.removeEventListener('pointerdown', onPointerDown);
      canvas.removeEventListener('pointermove', onPointerMove);
      canvas.removeEventListener('pointerup', onPointerUp);
      canvas.removeEventListener('pointercancel', onPointerUp);
      canvas.removeEventListener('pointerleave', onPointerLeave);
      canvas.removeEventListener('dblclick', onDoubleClick);
    };
  }, [frozen, onAnnotationsChange, onSelect, onSelectLink, onSelectMany]);

  useImperativeHandle(
    handle,
    (): GraphHandle => ({
      fit() {
        fitMode.current = 'once';
        dirty.current = true;
      },
      zoomBy(factor: number) {
        fitMode.current = 'off';
        const t = transform.current;
        const cx = size.current.width / 2;
        const cy = size.current.height / 2;
        const k = clamp(t.k * factor, MIN_ZOOM, MAX_ZOOM);
        t.x = cx - ((cx - t.x) / t.k) * k;
        t.y = cy - ((cy - t.y) / t.k) * k;
        t.k = k;
        dirty.current = true;
      },
      centerOn(id: string) {
        const node = live.current.model.byId.get(id);
        if (!node) return;
        fitMode.current = 'off';
        const t = transform.current;
        t.k = clamp(Math.max(t.k, 1.1), MIN_ZOOM, MAX_ZOOM);
        t.x = size.current.width / 2 - node.x * t.k;
        t.y = size.current.height / 2 - node.y * t.k;
        dirty.current = true;
      },
      frame(ids: readonly string[]) {
        const nodes = ids.flatMap((id) => live.current.model.byId.get(id) ?? []);
        if (nodes.length === 0) return;
        fitMode.current = 'off';
        const minX = Math.min(...nodes.map((node) => node.x));
        const maxX = Math.max(...nodes.map((node) => node.x));
        const minY = Math.min(...nodes.map((node) => node.y));
        const maxY = Math.max(...nodes.map((node) => node.y));
        const { width, height } = size.current;
        const t = transform.current;
        t.k = clamp(Math.min(width / (maxX - minX + 240), height / (maxY - minY + 240), 1.4), MIN_ZOOM, MAX_ZOOM);
        t.x = width / 2 - ((minX + maxX) / 2) * t.k;
        t.y = height / 2 - ((minY + maxY) / 2) * t.k;
        dirty.current = true;
      },
      reheat() {
        simulation.current?.alpha(0.9).restart();
        dirty.current = true;
      },
      unpinAll() {
        const pinned = live.current.model.nodes.filter((node) => (node.fx ?? null) !== null || (node.fy ?? null) !== null);
        const before = new Map(pinned.map((node) => [node.id, placeOf(node)]));
        for (const node of pinned) {
          node.fx = null;
          node.fy = null;
        }
        if (pinned.length > 0) movedRef.current?.(before, new Map(pinned.map((node) => [node.id, placeOf(node)])));
        dirty.current = true;
      },
      place(places: ReadonlyMap<string, NodePlace>) {
        const { model } = live.current;
        simulation.current?.stop();
        for (const [id, place] of places) {
          const node = model.byId.get(id);
          if (!node) continue;
          const lane = place.fy === null ? lanesRef.current?.get(id) : undefined;
          node.x = place.x;
          node.y = lane === undefined ? place.y : lane * laneStretch.current;
          node.fx = place.fx;
          node.fy = place.fy;
          node.vx = 0;
          node.vy = 0;
        }
        if (layoutRef.current !== 'timeline') placeDocked(model);
        announceMove(model);
        dirty.current = true;
      },
      exportPng(filename: string) {
        exportPng(live.current, filename);
      },
      snapshot(keep?: (id: string) => boolean) {
        const state = live.current;
        if (!keep) return renderPng(state)?.toDataURL('image/png') ?? null;
        const removed = new Set(state.model.nodes.filter((node) => !keep(node.id)).map((node) => node.id));
        const model = withoutNodes(state.model, removed);
        if (model.nodes.length === 0) return null;
        return renderPng({
          ...state,
          model,
          labelMode: model.nodes.length <= 80 ? 'all' : state.labelMode,
          sceneGroups: [],
          fade: null,
        })?.toDataURL('image/png') ?? null;
      },
    }),
    [handle],
  );

  return (
    <div
      ref={containerRef}
      className="absolute inset-0 z-0 block isolate overflow-hidden touch-none bg-plane"
    >
      <canvas ref={canvasRef} className="absolute inset-0 block size-full touch-none" />
      {textEditor && (
        <textarea
          ref={textInputRef}
          rows={1}
          className="absolute z-20 min-w-[120px] resize-none overflow-hidden whitespace-pre rounded-[3px] border border-dashed border-accent bg-transparent p-0 outline-none"
          style={{
            left: textEditor.x * transform.current.k + transform.current.x,
            top: textEditor.y * transform.current.k + transform.current.y,
            font: fontSpec({ ...live.current.annotationStyle, id: '', kind: 'text', x: 0, y: 0, x2: 0, y2: 0 }, transform.current.k),
            lineHeight: fontOf(live.current.annotationStyle).lineHeight,
            color: live.current.annotationStyle.color,
            fieldSizing: 'content',
          } as CSSProperties}
          placeholder="Type…"
          spellCheck={false}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === 'Escape' || (event.key === 'Enter' && (event.ctrlKey || event.metaKey))) {
              event.preventDefault();
              event.currentTarget.blur();
            }
          }}
          onBlur={(event) => {
            const text = event.currentTarget.value.replace(/\s+$/, '');
            if (text.trim()) {
              const created: Annotation = { id: crypto.randomUUID(), kind: 'text', x: textEditor.x, y: textEditor.y, x2: textEditor.x, y2: textEditor.y, text, seed: newSeed(), ...live.current.annotationStyle };
              const target = findNodeAt(live.current.model, { x: textEditor.x, y: textEditor.y }, transform.current.k, layoutRef.current === 'timeline' ? axis.current : null);
              onAnnotationsChange([...live.current.annotations, bindAnnotation(created, () => target, false)]);
            }
            setTextEditor(null);
          }}
        />
      )}
      <div
        ref={tooltipRef}
        className="pointer-events-none absolute left-0 top-0 z-15 w-max min-w-[176px] max-w-[min(340px,calc(100%-24px))] rounded-ui border border-hairline-strong bg-surface-1 px-[11px] py-[9px] opacity-0 shadow-pop transition-opacity duration-90 data-[visible=true]:opacity-100"
        role="tooltip"
        aria-hidden={hover === null}
        data-visible={hover !== null}
      >
        {hover?.type === 'node' && hover.node.kind === 'swap' && <SwapTip node={hover.node} model={model} />}
        {hover?.type === 'node' && hover.node.kind !== 'swap' && <NodeTip model={model} node={hover.node} ips={ipLinks?.get(hover.node.id)} entities={entityInfo?.get(hover.node.id)} bridge={bridges.get(hover.node.id)} />}
        {hover?.type === 'link' && <LinkTip link={hover.link} bridge={bridgeLinks.get(hover.link.id)} />}
      </div>
    </div>
  );
}

const NO_BRIDGES: Bridges = new Map();
const KIND_LABEL: Record<GraphNode['kind'], string> = {
  contract: 'Contract',
  eoa: 'Wallet',
  swap: 'Swap',
};

const TIP_ASSETS = 4;

const TIP_FACTS = 8;

function EntityTip({ graph }: { graph: GraphEntity }) {
  const { entity } = graph;
  const risk = entity.risk_override ?? entity.risk;
  const facts = graph.facts.filter((fact) => !fact.redacted && (fact.value ?? '').trim() !== '');
  const rows: Array<[string, string]> = [];
  if (entity.parent) rows.push(['Part of', entity.parent.name]);
  if (entity.aliases.length > 0) rows.push(['Aliases', entity.aliases.join(', ')]);
  if (entity.jurisdiction) rows.push(['Jurisdiction', entity.jurisdiction]);
  if (entity.website) rows.push(['Website', entity.website]);
  if (entity.categories.length > 0) rows.push(['Categories', entity.categories.map((category) => category.name).join(', ')]);
  for (const fact of facts.slice(0, TIP_FACTS)) rows.push([humanize(fact.field), fact.value ?? '']);
  const more = facts.length - TIP_FACTS;
  return (
    <div className="mt-[7px] border-t border-hairline pt-[7px]">
      <div className="flex items-baseline gap-2">
        <span className="min-w-0 flex-1 break-words text-xs font-semibold text-text-primary">{entity.name}</span>
        <span className="shrink-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">
          {entity.kind.replace(/_/g, ' ')}{risk && risk !== 'none' ? ` · ${risk}` : ''}
        </span>
      </div>
      {rows.length > 0 && (
        <dl className="m-0 mt-[3px] grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-[2px] text-[11px] [&_dd]:m-0 [&_dd]:[overflow-wrap:anywhere] [&_dt]:text-text-muted">
          {rows.map(([label, value], index) => (
            <div key={`${label}-${index}`} className="contents">
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
      )}
      {more > 0 && <div className="mt-[2px] text-[10px] text-text-muted">+{more} more</div>}
      {entity.description && <p className="m-0 mt-[3px] line-clamp-3 text-[11px] text-text-secondary">{entity.description}</p>}
    </div>
  );
}

function SwapTip({ node, model }: { node: GraphNode; model: GraphModel }) {
  const swaps = swapsOf(model.linksByNode.get(node.id));
  const totals = swapTotals(swaps);
  const own = swaps.every(isOwnSwap);
  return (
    <>
      <div className="flex items-center gap-[6px]">
        <Dot tone="swap" />
        <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">
          <span>{own ? 'Swap to itself' : 'Swap'}</span>{swaps.length > 1 && <span data-no-i18n> ×{swaps.length}</span>}
        </span>
      </div>
      <div className="mt-[5px] grid gap-[3px] text-xs tabular-nums" data-no-i18n>
        {totals.slice(0, TIP_ASSETS).map((total) => (
          <div key={total.key}>
            <span className="text-text-secondary">{total.paid}</span> <span className="text-series-swap">→</span> <span className="font-semibold text-text-primary">{total.got}</span>
            {total.count > 1 && <span className="text-text-muted"> ×{total.count}</span>}
          </div>
        ))}
        {totals.length > TIP_ASSETS && <div className="text-text-muted">+{totals.length - TIP_ASSETS}</div>}
      </div>
      <div className="mt-[5px] text-[11px] text-text-muted" data-no-i18n>{[...new Set(swaps.flatMap((swap) => swap.protocols))].join(', ')}</div>
    </>
  );
}

function NodeTip({ node, model, ips, entities, bridge }: { node: GraphNode; model: GraphModel; ips?: IpWalletLink[]; entities?: GraphEntity[]; bridge?: BridgeMark }) {
  const tokens = netFlow(node).filter((flow) => !flow.native && flow.amount !== 0n);
  const systemLabel = getPrimarySystemLabel(node.systemLabels);
  const moved = edgesOf(model, node.id);

  return (
    <>
      <div className="flex items-center gap-[6px]">
        <Dot tone={bridge ? 'bridge' : node.kind} />
        <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">
          {KIND_LABEL[node.kind]}{node.root && ' · root'}
        </span>
      </div>
      {bridge && <BridgeNote name={bridge.name} text="Bridge to other chains" />}
      {systemLabel && (
        <div className="mt-[3px] break-words text-[13px] font-semibold text-text-primary">
          {systemLabel.value}
        </div>
      )}
      <WarningTags labels={node.systemLabels} className="mt-[3px]" />
      <div className="mb-[7px] mt-[3px] break-all font-mono-ui text-xs text-text-secondary">
        {shortAddress(node.id, 12, 8)}
      </div>
      <dl className="m-0 grid gap-[3px] text-xs [&>div]:flex [&>div]:items-baseline [&>div]:justify-between [&>div]:gap-3 [&_dt]:min-w-0 [&_dt]:truncate [&_dd]:shrink-0 [&_dd]:whitespace-nowrap [&_dd]:m-0 [&_dd]:tabular-nums [&_dt]:text-text-muted">
        <div>
          <dt>In</dt>
          <dd>
            {formatEth(node.valueIn)} {nativeSymbol()} · {formatCount(node.inCount)} tx <Fiat edges={moved.incoming} />
          </dd>
        </div>
        <div>
          <dt>Out</dt>
          <dd>
            {formatEth(node.valueOut)} {nativeSymbol()} · {formatCount(node.outCount)} tx <Fiat edges={moved.outgoing} />
          </dd>
        </div>
        <div>
          <dt>Peers</dt>
          <dd>{formatCount(node.degree)}</dd>
        </div>
        {node.lastBlock > 0 && (
          <div>
            <dt>Blocks</dt>
            <dd>
              {node.firstBlock === node.lastBlock
                ? `#${formatCount(node.firstBlock)}`
                : `#${formatCount(node.firstBlock)} – #${formatCount(node.lastBlock)}`}
            </dd>
          </div>
        )}
      </dl>
      {entities?.map((graph) => <EntityTip key={graph.entity.id} graph={graph} />)}
      {ips && ips.length > 0 && (
        <div className="mt-[7px] border-t border-hairline pt-[7px]">
          <div className="mb-[3px] text-[10px] uppercase tracking-[0.07em] text-series-focus">IP (TLS)</div>
          <dl className="m-0 grid gap-[3px] text-xs [&>div]:flex [&>div]:items-baseline [&>div]:justify-between [&>div]:gap-3 [&_dt]:min-w-0 [&_dt]:truncate [&_dd]:shrink-0 [&_dd]:whitespace-nowrap [&_dd]:m-0 [&_dd]:tabular-nums [&_dt]:font-mono-ui">
            {ips.slice(0, 3).map((link) => (
              <div key={link.src_ip}>
                <dt>{link.src_ip}</dt>
                <dd className="text-text-muted">{Math.round(link.score * 100)}%</dd>
              </div>
            ))}
          </dl>
        </div>
      )}
      {tokens.length > 0 && (
        <dl className="m-0 mt-[7px] grid gap-[3px] border-t border-hairline pt-[7px] text-xs [&>div]:flex [&>div]:items-baseline [&>div]:justify-between [&>div]:gap-3 [&_dt]:min-w-0 [&_dt]:truncate [&_dd]:shrink-0 [&_dd]:whitespace-nowrap [&_dd]:m-0 [&_dd]:tabular-nums [&_dt]:font-mono-ui [&_dt]:text-series-token">
          {tokens.slice(0, TIP_ASSETS).map((flow) => (
            <div key={flow.key}>
              <dt>{assetLabel(flow)}</dt>
              <dd>
                {flow.amount > 0n ? '+' : ''}
                {formatUnits(flow.amount, flow.decimals)}
              </dd>
            </div>
          ))}
          {tokens.length > TIP_ASSETS && (
            <div>
              <dt>…</dt>
              <dd>+{formatCount(tokens.length - TIP_ASSETS)} more</dd>
            </div>
          )}
        </dl>
      )}
    </>
  );
}

function BridgeNote({ name, text }: { name: string | null; text: string }) {
  return (
    <div className="mt-[3px] text-xs font-semibold text-series-bridge">
      <span>{text}</span>{name && <span data-no-i18n> · {name}</span>}
    </div>
  );
}

function LinkTip({ link, bridge }: { link: GraphLink; bridge?: LinkBridge }) {
  const swaps = link.txs.flatMap((tx) => edgeSwap(tx) ?? []);
  return (
    <>
      <div className="flex items-center gap-[6px]">
        <Dot tone={link.tone === 'approval' || link.tone === 'swap' ? link.tone : link.tone === 'deployment' ? 'contract' : link.tone === 'call' || link.tone === 'wrap' || link.tone === 'system' ? 'quiet' : link.tone === 'eth' ? 'eoa' : 'token'} />
        <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">
          {toneLabel(link.tone)}
        </span>
      </div>
      <div className="mb-[7px] mt-[3px] break-all font-mono-ui text-xs">
        {addressName(link.source.id, 8, 4)} → {addressName(link.target.id, 8, 4)}
      </div>
      {bridge && <BridgeNote name={bridge.name} text={bridge.flow === 'out' ? 'Left the chain through a bridge' : 'Arrived through a bridge'} />}
      <dl className="m-0 grid gap-[3px] text-xs [&>div]:flex [&>div]:items-baseline [&>div]:justify-between [&>div]:gap-3 [&_dt]:min-w-0 [&_dt]:truncate [&_dd]:shrink-0 [&_dd]:whitespace-nowrap [&_dd]:m-0 [&_dd]:tabular-nums [&_dt]:text-text-muted">
        {swaps.slice(0, TIP_ASSETS).map((swap, index) => (
          <div key={index}>
            <dt>{swapSummary(swap)}</dt>
          </div>
        ))}
        {swaps.length > TIP_ASSETS && (
          <div>
            <dt>…</dt>
            <dd>+{formatCount(swaps.length - TIP_ASSETS)} swaps</dd>
          </div>
        )}
        {link.assets.slice(0, TIP_ASSETS).map((flow) => (
          <div key={flow.key}>
            <dt>{assetLabel(flow)}</dt>
            <dd>
              {formatUnits(flow.amount, flow.decimals)} · {formatCount(flow.count)} tx <Fiat edges={link.txs} asset={flow.key} />
            </dd>
          </div>
        ))}
        {link.assets.length > TIP_ASSETS && (
          <div>
            <dt>…</dt>
            <dd>+{formatCount(link.assets.length - TIP_ASSETS)} assets</dd>
          </div>
        )}
        <LinkActs edges={link.txs} limit={TIP_FACTS} />
      </dl>
    </>
  );
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function fitTarget(
  model: GraphModel,
  size: { width: number; height: number },
): Transform | null {
  const bounds = contentBounds(model);
  if (!bounds || size.width === 0) return null;
  const padding = 72;
  const width = Math.max(bounds.maxX - bounds.minX, 1);
  const height = Math.max(bounds.maxY - bounds.minY, 1);
  const k = clamp(
    Math.min((size.width - padding * 2) / width, (size.height - padding * 2) / height),
    MIN_ZOOM,
    1.6,
  );
  return {
    k,
    x: size.width / 2 - ((bounds.minX + bounds.maxX) / 2) * k,
    y: size.height / 2 - ((bounds.minY + bounds.maxY) / 2) * k,
  };
}

function ease(current: Transform, goal: Transform | null): boolean {
  if (!goal) return true;
  const rate = 0.16;
  current.x += (goal.x - current.x) * rate;
  current.y += (goal.y - current.y) * rate;
  current.k += (goal.k - current.k) * rate;
  const close =
    Math.abs(goal.x - current.x) < 0.5 &&
    Math.abs(goal.y - current.y) < 0.5 &&
    Math.abs(goal.k - current.k) < 0.001;
  if (close) {
    current.x = goal.x;
    current.y = goal.y;
    current.k = goal.k;
  }
  return close;
}

function renderPng(
  state: {
    model: GraphModel;
    palette: VizPalette;
    searchMatches: Set<string>;
    labelMode: LabelMode;
    selectedId: string | null;
    sceneGroups?: SceneGroup[];
    networks?: Networks | null;
    fade?: SceneFade | null;
    nodeColors?: ReadonlyMap<string, readonly string[]> | null;
  },
): HTMLCanvasElement | null {
  const bounds = contentBounds(state.model);
  if (!bounds) return null;

  const scale = 2;
  const padding = 64;
  const width = Math.min(3600, Math.max(1200, bounds.maxX - bounds.minX + padding * 2));
  const height = Math.min(3600, Math.max(800, bounds.maxY - bounds.minY + padding * 2));

  const canvas = document.createElement('canvas');
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;

  const transform = fitTarget(state.model, { width, height });
  if (!transform) return null;

  drawScene(ctx, {
    model: state.model,
    palette: state.palette,
    transform,
    width,
    height,
    dpr: scale,
    activeId: null,
    selectedId: state.selectedId,
    highlightNodes: null,
    highlightLinks: null,
    searchMatches: state.searchMatches,
    focusMix: 0,
    labelMode: state.labelMode === 'none' ? 'none' : state.labelMode === 'all' ? 'all' : 'auto',
    time: 0,
    showGrid: false,
    showFlow: false,
    groups: state.sceneGroups,
    networks: state.networks,
    fade: state.fade,
    nodeColors: state.nodeColors,
  });

  return canvas;
}

function exportPng(state: Parameters<typeof renderPng>[0], filename: string): void {
  const canvas = renderPng(state);
  if (!canvas) return;
  canvas.toBlob((blob) => {
    if (!blob) return;
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = filename;
    anchor.click();
    URL.revokeObjectURL(url);
  }, 'image/png');
}
