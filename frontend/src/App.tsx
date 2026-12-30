import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';

import { ApiError, canvasContext, currentCanvasContext, fetchChains, fetchCoverage, fetchHead, fetchHistogram, fetchInterplayScan, setCanvasContext } from './api/client';
import { accountApi, canEditCanvas, canvasApi, isUserLabelSource, labelApi, type SourcedLabel, type CanvasInfo, type CanvasVersion, type Me, type OwnerRequest, type UserLabel } from './api/account';
import type {
  AddressLabel,
  ChainInfo,
  CoverageResponse,
  GraphEdge,
  GraphResponse,
  GraphRoot,
  GraphScope,
  HistogramResponse,
  RpcConfirmation,
  TraceSettings,
} from './api/types';
import { BridgeCrossing } from './components/BridgeCrossing';
import { RiskPanel } from './components/RiskPanel';
import { TraceDialog } from './components/TraceDialog';
import { SmartImportPanel } from './components/SmartImportPanel';
import { EntitiesPanel, InterplayPanel } from './components/EntityPanels';
import { mergeGraphs, mergeTraces, withoutTaint } from './lib/mergeGraph';
import { readTrace, writeTrace } from './lib/traceSettings';
import { useGraphEntities } from './lib/useGraphEntities';
import { collapseByEntity, entityIdOf, entityNodeId, isAddressNode, isEntityNode, peekedIds, graftAround, placeRoute, ringAround, routeTo, strayed } from './graph/entityView';
import { DetailsDrawer } from './components/DetailsDrawer';
import { EdgeInspector } from './components/ContextInspector';
import { MultiInspector } from './components/multi/MultiInspector';
import {
  IconArrow, IconBuilding, IconDownload, IconDiamond, IconEllipse, IconEye, IconFilter, IconFit, IconFolder, IconFreeze, IconNewCanvas,
  IconGroups, IconImport, IconInbox, IconJson, IconLegend, IconLine, IconOverview, IconPencil, IconPointer, IconPulse,
  IconRectangle, IconRows, IconSave, IconSearch, IconServer, IconSettings, IconShare, IconSnapshot, IconTag, IconTarget,
  IconGraph, IconLanes, IconPin, IconText, IconTimeline, IconUnpin, IconUsers, IconZoomIn, IconZoomOut,
} from './components/Icons';
import { DockArea, type DockWindow } from './components/dock/DockArea';
import { createDockStore, isShown, useDockStore, type DockLayout } from './components/dock/layout';
import { RailMenu, type RailGroup, type RailEntry } from './components/RailMenu';
import { AnnotatePanel } from './components/AnnotatePanel';
import { FocusControl } from './components/FocusControl';
import { useAddressForm } from './lib/useAddressForm';
import { readCanvasState, writeCanvasState } from './lib/persist';
import { CanvasHistory, inherit, type CanvasSnapshot, type LayoutSnapshot, type LoadRun, type NodePlace, type Travel } from './lib/canvasHistory';
import { findHotkey, hotkeyLabel, type HotkeyId } from './lib/hotkeys';
import { WORKSPACE_PANELS, WORKSPACE_TITLES, WorkspacePanelBody, type WorkspacePanel } from './components/SidePanel';
import { BlockRangePanel } from './components/BlockRangePanel';
import { Timeline, type BlockBounds } from './components/Timeline';
import { AddressForm } from './components/AddressForm';
import { TopBar } from './components/TopBar';
import { getFilterActivity } from './components/filterActivity';
import { RpcConfirm } from './components/RpcConfirm';
import { CommandPalette, type Command } from './components/CommandPalette';
import { ViewPanel, type Toggle } from './components/ViewPanel';
import { TrailPanel } from './components/TrailPanel';
import { SwapInspector } from './components/SwapInspector';
import { bridgeLinks, bridgesOf } from './lib/bridges';
import { MAX_STOPS, findTrail, placeTrail, trailMarks } from './lib/trail';
import { crossingAmounts, crossingOf, foldCrossed } from './lib/crossChain';
import { fetchPassages, passageLayer, summarize, touchKey, type Passage } from './lib/passages';
import { BridgePanel } from './components/BridgePanel';
import { isRemotePlace, placeOf } from './lib/place';
import { fetchCanvasGraph, fetchCanvasTraces, NetworkConfirmationRequired } from './api/canvasGraph';
import { rehomeRoots } from './lib/networks';
import { networksOf } from './graph/networks';
import { CrossingCard } from './components/CrossingCard';
import { foldSwaps, isSwapNode, swapsOf } from './lib/swapNodes';
import { readViewSettings, writeViewSettings, type PerView, type ViewKind } from './lib/viewSettings';
import { ShortcutsHelp } from './components/ShortcutsHelp';
import { CanvasSearch } from './components/CanvasSearch';
import { searchNodes } from './lib/nodeSearch';
import { AccountMenu, type AccountAction } from './components/account/AccountMenu';
import { AuthDialog } from './components/account/AuthDialog';
import { type SaveState } from './components/account/CanvasControls';
import { CanvasesDialog } from './components/account/CanvasesDialog';
import { InfoDialog } from './components/account/InfoDialog';
import { LabelsDialog } from './components/account/LabelsDialog';
import { LabelSourcesPanel } from './components/account/LabelSourcesPanel';
import { LabelTable } from './components/labels/LabelTable';
import { TasksPanel } from './components/tasks/TasksPanel';
import { CasePanel } from './components/cases/CasePanel';
import { CaseScreen } from './components/cases/CaseScreen';
import { TargetComments } from './components/cases/Comments';
import { useCase } from './lib/useCase';
import { RawPanel, type RawFocus } from './components/raw/RawPanel';
import { useTasks } from './lib/useTasks';
import { useLabelFetch } from './lib/useLabelFetch';
import { RpcNodesPanel } from './components/account/RpcNodesPanel';
import { RpcDiscoveryIndicator } from './components/RpcDiscoveryIndicator';
import { TlsDeanonDialog } from './components/account/TlsDeanonDialog';
import { NodeLabels } from './components/account/NodeLabels';
import { ProfileDialog } from './components/account/ProfileDialog';
import { SaveCanvasDialog } from './components/account/SaveCanvasDialog';
import { SnapshotDialog } from './components/account/SnapshotDialog';
import { ShareDialog } from './components/account/ShareDialog';
import { TeamsDialog } from './components/account/TeamsDialog';
import { NodeRegistry } from './components/registry/NodeRegistry';
import { EntityRegistryPanel } from './components/registry/EntityRegistryPanel';
import { ClaimsPanel } from './components/registry/ClaimsPanel';
import { RegistrySettingsDialog } from './components/registry/RegistrySettingsDialog';
import { registryApi, type AddressInfo, type EntityRef, type GraphEntity, type Relation } from './api/registry';
import { RelateEntities } from './components/multi/EntitySummary';
import { ReportDialog, type ReportMode } from './components/ReportDialog';
import { Modal, errorText } from './components/Modal';
import { MonitorPanel } from './components/monitor/MonitorPanel';
import { Button, Panel } from './components/ui';
import { ExchangeDialog } from './components/registry/ExchangeDialog';
import { KeptAddresses } from './components/KeptAddresses';
import { useEntityViewSettings } from './lib/entityViewSettings';
import { RawGraphPanel, type Mirror, type RawIds } from './components/raw/RawGraphPanel';
import { RelationPanel } from './components/registry/RelationPanel';
import { RawTxDetails } from './components/raw/RawTxDetails';
import { GraphCanvas, type CanvasEntityLink, type CanvasLayout, type GraphHandle } from './graph/GraphCanvas';
import { createHoverBus } from './graph/hoverBus';
import { DEFAULT_ANNOTATION_STYLE, type Annotation, type AnnotationStyle, type AnnotationTool } from './graph/annotations';
import { DIM, type LabelMode } from './graph/draw';
import { getNodeDisplayName, truncateCanvasLabel } from './graph/labels';
import {
  DEFAULT_FILTERS,
  EMPTY_MODEL,
  buildGraph,
  detachedModel,
  positionsOf,
  withoutNodes,
  type GraphFilters,
  type GraphModel,
  type NodePosition,
} from './graph/model';
import { clampRange, indexedWithin, mergeSpans, sameRange, type BlockLimits, type BlockSpan } from './lib/blockRange';
import type { ImportPlan } from './lib/screener';
import { chainFamily, parseAddressInput, readStoredChain, rememberChains, setActiveChain, setAddressForm, storeChain, chainName } from './lib/chain';
import {
  documentBytes,
  fingerprint,
  parseDocument,
  restoredPositions,
  toDocument,
  type CanvasDocument,
  type CanvasState, type SavedPosition } from './lib/canvasDocument';
import { clearSession, readLastCanvas, readSession, writeLastCanvas, writeSession } from './lib/session';
import { applySelection, component, grow, invert, neighborsOnly, shrink, type SelectMode } from './lib/selection';
import { useAccount } from './lib/useAccount';
import { setFiatChain, setFiatSettings, useFiatFloor, useFiatRequest } from './lib/fiat';
import { FiatControls } from './components/Fiat';
import { useTlsLinks } from './lib/useTlsLinks';
import { addToGroup, hiddenSets, nextGroupColor, withoutTxs, type GraphGroup } from './lib/groups';
import { registryChanged } from './lib/registryEvents';
import { downloadJson, graphExport } from './lib/exportGraph';
import { focusSets, readFocus, selectionFocus, writeFocus, type FocusSettings } from './lib/focus';
import { GroupPicker } from './components/GroupPicker';
import { GroupsPanel } from './components/GroupsPanel';
import { IconEyeOff, IconFocus } from './components/Icons';
import { formatRelative } from './lib/format';
import { useMonitor, type Health } from './lib/useMonitor';
import { readPalette, useTheme, type VizPalette } from './lib/theme';
import { addressName, applyLabelDisplay, clearLabelMarks, mainLabel, reloadLabelMarks, setDisplayChain, useLabelDisplay } from './lib/labelDisplay';
import { flag, useStored, useStoredSet, type Parse } from './lib/stored';
import { clearLayout, readLayout, useLayoutWriter } from './lib/layoutStore';

const INITIAL_SELECTION: BlockBounds = { from: 21_000_000, to: 21_000_010 };
const SCAN_DEPTH = 2;
const FALLBACK_LIMITS = { maxDepth: 5, maxRoots: 64, maxBlocks: Number.POSITIVE_INFINITY };
const HEAD_WINDOW = 100;
const NO_EDGES: GraphEdge[] = [];
const ANNOTATIONS_KEY = 'ledgerscope:annotations:v1';
function readAnnotations(): Annotation[] {
  try { const stored = localStorage.getItem(ANNOTATIONS_KEY); return stored ? JSON.parse(stored) as Annotation[] : []; } catch { return []; }
}

const WORKSPACE_ICONS: Record<WorkspacePanel, React.ReactNode> = {
  addresses: <IconSearch />,
  advanced: <IconFit />,
  timeline: <IconTimeline />,
  filters: <IconFilter />,
  groups: <IconGroups />,
  focus: <IconFocus />,
  legend: <IconLegend />,
  stats: <IconOverview />,
  tls: <IconTarget />,
  draw: <IconSettings />,
  entities: <IconBuilding />,
  interplay: <IconUsers />,
  risk: <IconPulse />,
  registry: <IconBuilding />,
  claims: <IconInbox />,
  case: <IconFolder />,
  rpc: <IconServer />,
  labelsrc: <IconTag />,
  smartimport: <IconImport />,
};

type CanvasKind = CanvasLayout | 'entities';
const CANVAS_WINDOW: Record<CanvasKind, string> = { graph: 'canvas-graph', timeline: 'canvas-timeline', entities: 'canvas-entities' };
const CANVAS_KINDS: CanvasKind[] = ['graph', 'timeline', 'entities'];
const CANVAS_CAMERA_KEY: Record<CanvasKind, string | undefined> = {
  graph: undefined,
  timeline: 'ledgerscope.camera.timeline',
  entities: 'ledgerscope.camera.entities',
};
const NO_ANNOTATIONS: Annotation[] = [];
const NO_GROUPS: GraphGroup[] = [];
const NO_PEEK: string[] = [];
const NO_LINKS: CanvasEntityLink[] = [];

function pairKey(a: string, b: string): string {
  return a < b ? `${a}|${b}` : `${b}|${a}`;
}
const VIEW_PANELS_KEY = 'ledgerscope:view-panels:v1';
const VIEW_PANEL_ID: Record<ViewKind, string> = { graph: 'view-graph', timeline: 'view-timeline', entities: 'view-entities', rawgraph: 'view-rawgraph' };
const VIEW_PANEL_TITLE: Record<ViewKind, string> = { graph: 'Graph settings', timeline: 'Timeline settings', entities: 'Entity view settings', rawgraph: 'Raw graph settings' };
const VIEW_KINDS: ViewKind[] = ['graph', 'timeline', 'entities', 'rawgraph'];
const PEEK_TRAIL = 4;
const canvasHover = createHoverBus();
const ignoreAnnotations = () => undefined;
const ignoreRawModel = () => undefined;

function DetailsHost({ onHosts }: { onHosts: (change: (current: HTMLElement[]) => HTMLElement[]) => void }) {
  const host = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    onHosts((current) => [...current, element]);
    return () => onHosts((current) => current.filter((item) => item !== element));
  }, [onHosts]);
  return <div ref={host} className="h-full overflow-y-auto overscroll-contain" />;
}

const DOCK_DEFAULTS: DockLayout = {
  groups: [
    { id: 'canvas-graph', tabs: ['canvas-graph'], active: 'canvas-graph', mode: 'docked', edge: 'center', col: 0, width: 640, height: 420, share: 1.6, span: 1, rect: { x: 120, y: 48, w: 760, h: 520 }, z: 5 },
    { id: 'canvas-timeline', tabs: ['canvas-timeline'], active: 'canvas-timeline', mode: 'docked', edge: 'center', col: 0, width: 640, height: 320, share: 1, span: 1, rect: { x: 160, y: 120, w: 820, h: 380 }, z: 6 },
    { id: 'canvas-entities', tabs: ['canvas-entities'], active: 'canvas-entities', mode: 'docked', edge: 'center', col: 0, width: 640, height: 360, share: 1, span: 1, rect: { x: 200, y: 160, w: 760, h: 460 }, z: 7 },
    { id: 'workspace', tabs: [...WORKSPACE_PANELS], active: 'addresses', mode: 'floating', edge: 'left', col: 0, width: 300, height: 240, share: 1, span: 1, rect: { x: 8, y: 6, w: 300, h: 640 }, z: 1 },
    { id: 'inspector', tabs: ['inspector'], active: 'inspector', mode: 'docked', edge: 'right', col: 0, width: 264, height: 280, share: 1, span: 1, rect: { x: 100_000, y: 8, w: 300, h: 600 }, z: 2 },
    { id: 'monitor', tabs: ['monitor'], active: 'monitor', mode: 'docked', edge: 'bottom', col: 0, width: 420, height: 220, share: 1, span: 1, rect: { x: 100_000, y: 8, w: 520, h: 640 }, z: 3 },
    { id: 'tasks', tabs: ['tasks'], active: 'tasks', mode: 'floating', edge: 'right', col: 0, width: 340, height: 320, share: 1, span: 1, rect: { x: 100_000, y: 8, w: 380, h: 480 }, z: 8 },
    { id: 'labeltable', tabs: ['labeltable'], active: 'labeltable', mode: 'floating', edge: 'bottom', col: 0, width: 760, height: 420, share: 1, span: 1, rect: { x: 340, y: 40, w: 780, h: 580 }, z: 9 },
    { id: 'transactions', tabs: ['transactions'], active: 'transactions', mode: 'docked', edge: 'bottom', col: 0, width: 420, height: 220, share: 1, span: 1, rect: { x: 100_000, y: 100_000, w: 820, h: 320 }, z: 4 },
    { id: 'rawgraph', tabs: ['rawgraph'], active: 'rawgraph', mode: 'floating', edge: 'bottom', col: 0, width: 760, height: 420, share: 1, span: 1, rect: { x: 360, y: 60, w: 900, h: 560 }, z: 10 },
    { id: 'rawnode', tabs: ['rawnode'], active: 'rawnode', mode: 'floating', edge: 'right', col: 0, width: 420, height: 420, share: 1, span: 1, rect: { x: 100_000, y: 60, w: 440, h: 560 }, z: 11 },
    { id: 'rawtx', tabs: ['rawtx'], active: 'rawtx', mode: 'floating', edge: 'right', col: 0, width: 440, height: 420, share: 1, span: 1, rect: { x: 100_000, y: 100, w: 480, h: 600 }, z: 12 },
    { id: 'relation', tabs: ['relation'], active: 'relation', mode: 'floating', edge: 'right', col: 0, width: 340, height: 320, share: 1, span: 1, rect: { x: 100_000, y: 80, w: 360, h: 320 }, z: 13 },
    { id: 'view-graph', tabs: ['view-graph'], active: 'view-graph', mode: 'floating', edge: 'right', col: 0, width: 280, height: 320, share: 1, span: 1, rect: { x: 320, y: 60, w: 280, h: 340 }, z: 13 },
    { id: 'view-timeline', tabs: ['view-timeline'], active: 'view-timeline', mode: 'floating', edge: 'right', col: 0, width: 280, height: 320, share: 1, span: 1, rect: { x: 360, y: 100, w: 280, h: 340 }, z: 14 },
    { id: 'view-entities', tabs: ['view-entities'], active: 'view-entities', mode: 'floating', edge: 'right', col: 0, width: 280, height: 320, share: 1, span: 1, rect: { x: 400, y: 140, w: 280, h: 340 }, z: 15 },
    { id: 'view-rawgraph', tabs: ['view-rawgraph'], active: 'view-rawgraph', mode: 'floating', edge: 'right', col: 0, width: 280, height: 320, share: 1, span: 1, rect: { x: 440, y: 180, w: 280, h: 340 }, z: 16 },
  ],
  pinned: ['transactions'],
  collapsed: [],
};

const dockStore = createDockStore(DOCK_DEFAULTS, 'ledgerscope:dock:v2');
const OUTLINES_KEY = 'ledgerscope:entity-outlines:v1';

function readViewPanels(): ViewKind[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(VIEW_PANELS_KEY) ?? '[]');
    return Array.isArray(raw) ? VIEW_KINDS.filter((kind) => raw.includes(kind)) : [];
  } catch {
    return [];
  }
}

function readOutlines(): { all: boolean; ids: Set<string> } {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(OUTLINES_KEY) ?? 'null');
    if (typeof raw !== 'object' || raw === null) return { all: false, ids: new Set() };
    const record = raw as { all?: unknown; ids?: unknown };
    const ids = Array.isArray(record.ids) ? record.ids.filter((id): id is string => typeof id === 'string' && id.length <= 64).slice(0, 5000) : [];
    return { all: record.all === true, ids: new Set(ids) };
  } catch {
    return { all: false, ids: new Set() };
  }
}

const OPEN_PANELS_KEY = 'ledgerscope:open-panels:v1';
const MONITOR_OPEN_KEY = 'ledgerscope:monitor-open:v1';
const TASKS_OPEN_KEY = 'ledgerscope:tasks-open:v1';
const LABEL_TABLE_OPEN_KEY = 'ledgerscope:label-table-open:v1';
const RAW_GRAPH_OPEN_KEY = 'ledgerscope:raw-graph-open:v1';

const TRANSACTIONS_OPEN_KEY = 'ledgerscope:transactions-open:v1';

function readTransactionsOpen(): boolean {
  try {
    return localStorage.getItem(TRANSACTIONS_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}

function readRawGraphOpen(): boolean {
  try {
    return localStorage.getItem(RAW_GRAPH_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}

function readOpenPanels(): WorkspacePanel[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(OPEN_PANELS_KEY) ?? '[]');
    if (!Array.isArray(raw)) return [];
    const known = new Set<string>(WORKSPACE_PANELS);
    return [...new Set(raw.filter((id): id is WorkspacePanel => typeof id === 'string' && known.has(id)))];
  } catch {
    return [];
  }
}

function readTasksOpen(): boolean {
  try {
    return localStorage.getItem(TASKS_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}

function readLabelTableOpen(): boolean {
  try {
    return localStorage.getItem(LABEL_TABLE_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}

function readMonitorOpen(): boolean {
  try {
    return localStorage.getItem(MONITOR_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}
const selectPinned = (layout: DockLayout) => layout.pinned;
type Dialog = 'auth' | 'profile' | 'teams' | 'canvases' | 'labels' | 'rpc' | 'tls' | 'info' | 'save' | 'snapshot' | 'share' | 'registry' | 'exchange';

const SNAPSHOT_BUDGET = 7 * 1024 * 1024;
const AUTOSAVE_MS = 60_000;
const SESSION_WRITE_MS = 1_500;

const HEALTH_DOT: Record<Health, string> = {
  idle: 'bg-text-muted opacity-60',
  good: 'bg-good',
  degraded: 'bg-series-focus',
  failing: 'bg-critical',
  offline: 'bg-critical opacity-60',
};

const HEALTH_TITLE: Record<Health, string> = {
  idle: 'No RPC calls in the last minute',
  good: 'RPC nodes answer fine',
  degraded: 'Some RPC calls were retried in the last minute',
  failing: 'Many RPC calls fail',
  offline: 'The monitor is not connected to the server',
};
const LABEL_CHUNK = 200;

type DisplayMode = 'addresses' | 'entities';

const LABEL_OPTIONS = [
  { id: 'auto', title: 'Auto', hint: 'Show labels that fit at the current zoom' },
  { id: 'all', title: 'Always', hint: 'Show every label' },
  { id: 'none', title: 'Off', hint: 'Hide all labels' },
];

const DISPLAY_TITLE: Record<DisplayMode, string> = {
  addresses: 'Addresses',
  entities: 'Entities',
};

function urlParam(name: string): string | null {
  return new URLSearchParams(window.location.search).get(name);
}

function setUrlParam(name: string, value: string | null) {
  const url = new URL(window.location.href);
  for (const key of ['canvas', 'share']) url.searchParams.delete(key);
  if (value) url.searchParams.set(name, value);
  window.history.replaceState(null, '', url);
}

const LABEL_ORDER: Record<UserLabel['owner']['kind'], number> = { canvas: 0, case: 1, user: 2, team: 3, global: 4 };

function labelSource(label: UserLabel): string {
  if (label.owner.kind === 'team') return `team:${label.owner.team_name ?? ''}`;
  if (label.owner.kind === 'user') return 'you';
  return label.owner.kind;
}

function withUserLabels(graph: GraphResponse, fresh: Map<string, UserLabel[]>): GraphResponse {
  return {
    ...graph,
    nodes: graph.nodes.map((node) => {
      const mine = fresh.get(node.address.toLowerCase());
      if (!mine) return node;
      const ordered = [...mine].sort((a, b) => LABEL_ORDER[a.owner.kind] - LABEL_ORDER[b.owner.kind]);
      return {
        ...node,
        labels: [
          ...ordered.map((label) => ({ value: label.value, source: labelSource(label) })),
          ...node.labels.filter((label) => !isUserLabelSource(label.source)),
        ],
      };
    }),
  };
}

const REGISTRY_SOURCE = 'registry:';
const ENTITY_BATCH = 1000;

function withRegistryLabel(graph: GraphResponse, address: string, info: AddressInfo): GraphResponse {
  const id = address.toLowerCase();
  const best = info.attribution;
  return {
    ...graph,
    nodes: graph.nodes.map((node) => {
      if (node.address.toLowerCase() !== id) return node;
      const rest = node.labels.filter((label) => !label.source.startsWith(REGISTRY_SOURCE));
      if (!info.entity || !best) return { ...node, labels: rest };
      const path = best.path === 'direct' ? best.method : best.path;
      return { ...node, labels: [...rest, { value: info.entity.name, source: `${REGISTRY_SOURCE}${path}` }] };
    }),
  };
}

function withoutUserLabels(graph: GraphResponse): GraphResponse {
  return {
    ...graph,
    nodes: graph.nodes.map((node) => ({ ...node, labels: node.labels.filter((label) => !isUserLabelSource(label.source)) })),
  };
}

function chainOrder(defaultChain: number) {
  return (a: ChainInfo, b: ChainInfo) =>
    Number(b.chain_id === defaultChain) - Number(a.chain_id === defaultChain)
    || Number(b.rpc_nodes > 0) - Number(a.rpc_nodes > 0)
    || a.name.localeCompare(b.name);
}

function storedSelection(coverage: CoverageResponse, maxBlocks: number): BlockSpan[] | null {
  const indexed = indexedWithin(coverage.ranges, maxBlocks);
  if (indexed.length > 0) return indexed;
  if (coverage.chain_head === null) return null;
  return [{
    from: Math.max(coverage.chain_head - Math.min(10, HEAD_WINDOW), 0),
    to: coverage.chain_head,
  }];
}

const storedAnnotationStyle: Parse<AnnotationStyle> = (raw) => {
  if (typeof raw !== 'object' || raw === null) return undefined;
  const record = raw as Record<string, unknown>;
  const entries = Object.entries(DEFAULT_ANNOTATION_STYLE).map(([key, fallback]) => [key, typeof record[key] === typeof fallback ? record[key] : fallback]);
  return Object.fromEntries(entries) as AnnotationStyle;
};

function isPlainControl(target: HTMLElement | null): boolean {
  return target instanceof HTMLInputElement && ['checkbox', 'radio', 'range', 'color', 'button'].includes(target.type);
}

function placesOf(nodes: ReadonlyMap<string, GraphModel['nodes'][number]>, into = new Map<string, NodePosition>()): Map<string, NodePosition> {
  for (const [id, { x, y, fx, fy }] of nodes) {
    if (Number.isFinite(x) && Number.isFinite(y)) into.set(id, { x, y, vx: 0, vy: 0, fx, fy });
  }
  return into;
}

export default function App() {
  const [theme, setTheme] = useTheme();
  const [palette, setPalette] = useState<VizPalette>(() => readPalette());
  const [roots, setRoots] = useState<GraphRoot[]>([]);
  const confirmedChains = useRef(new Set<number>());
  const askingChain = useRef<number | null>(null);
  const [allNetworks, setAllNetworks] = useState(false);
  const [scope, setScope] = useState<GraphScope>('roots');
  const [ranges, setRanges] = useState<BlockSpan[]>([INITIAL_SELECTION]);
  const [activeRange, setActiveRange] = useState(0);
  const selection = ranges[activeRange] ?? ranges[0] ?? INITIAL_SELECTION;
  const [chains, setChains] = useState<ChainInfo[]>([]);
  const [chainId, setChainId] = useState<number | null>(null);
  const [defaultChain, setDefaultChain] = useState<number | null>(null);
  const [chainsLoaded, setChainsLoaded] = useState(false);

  const [response, setResponse] = useState<GraphResponse | null>(null);
  const [rawFocus, setRawFocus] = useState<RawFocus | null>(null);
  const [rawDetails, setRawDetails] = useState(false);
  const [rawKnown, setRawKnown] = useState<RawIds>(() => ({ nodes: new Set(), links: new Set() }));
  const rawGraphCanvas = useRef<GraphHandle | null>(null);
  const [rawNodeHosts, setRawNodeHosts] = useState<HTMLElement[]>([]);
  const [taintLayer, setTaintLayer] = useState<GraphResponse | null>(null);
  const [traceSeeds, setTraceSeeds] = useState<string[] | null>(null);
  const waitingTrace = useRef<{ seeds: string[]; settings: TraceSettings } | null>(null);
  const tracedChains = useRef(new Set<number>());
  const [history] = useState(() => new CanvasHistory<CanvasKind>());
  const [loadRun, setLoadRun] = useState<LoadRun | null>(null);
  const quietLoad = useRef(false);
  const updateGraphs = useCallback((update: (graph: GraphResponse) => GraphResponse) => {
    history.relabel(update);
    setResponse((current) => (current ? inherit(current, update(current)) : current));
    setTaintLayer((current) => (current ? inherit(current, update(current)) : current));
  }, [history]);
  const importFollowUp = useRef<{ roots: GraphRoot[]; ranges: BlockSpan[]; notice: string } | null>(null);
  const [traceSettings, setTraceSettings] = useState<TraceSettings>(readTrace);
  const [tracing, setTracing] = useState(false);
  const [coverage, setCoverage] = useState<CoverageResponse | null>(null);
  const [histogram, setHistogram] = useState<HistogramResponse | null>(null);
  const [coverageLoaded, setCoverageLoaded] = useState(false);
  const [primed, setPrimed] = useState(false);
  const [pending, setPending] = useState<RpcConfirmation | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [buildingFromId, setBuildingFromId] = useState<string | null>(null);
  const [buildFeedback, setBuildFeedback] = useState<{
    nodeId: string;
    kind: 'success' | 'info' | 'error';
    message: string;
  } | null>(null);
  const [incrementalLayoutVersion, setIncrementalLayoutVersion] = useState(0);
  const [restoredLayoutVersion, setRestoredLayoutVersion] = useState(0);

  const [filterState, setFilterState] = useState<GraphFilters>(DEFAULT_FILTERS);
  const [search, setSearch] = useState('');
  const [persisted] = useState(readCanvasState);
  const [selectedId, setSelectedId] = useState<string | null>(() => (persisted.selected.length === 1 ? persisted.selected[0] : null));
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set(persisted.selected));
  const [selectedLinkIds, setSelectedLinkIds] = useState<Set<string>>(() => new Set(persisted.selectedLinks));
  const selectedLinkId = selectedLinkIds.size === 1 ? [...selectedLinkIds][0] : null;
  const setSelectedLinkId = useCallback((id: string | null) => setSelectedLinkIds(id === null ? new Set() : new Set([id])), []);
  const [marked, setMarked] = useState<{ nodes: Set<string>; links: Set<string> }>(() => ({ nodes: new Set(persisted.markedNodes), links: new Set(persisted.markedLinks) }));
  const initialView = useMemo(() => readViewSettings(readOutlines().all), []);
  const [traceMode, setTraceMode] = useState(persisted.traceMode);
  const hasMarks = marked.nodes.size > 0 || marked.links.size > 0;
  const [removedNodeIds, setRemovedNodeIds] = useState<Set<string>>(() => new Set());
  const [hiddenTxs, setHiddenTxs] = useState<Set<string>>(() => new Set());
  const [groups, setGroups] = useState<GraphGroup[]>([]);
  const [focus, setFocus] = useState<FocusSettings>(readFocus);
  const [dimmed, setDimmed] = useState<Set<string>>(() => new Set());
  const [annotations, setAnnotations] = useState<Annotation[]>(readAnnotations);
  const [annotationTool, setAnnotationTool] = useState<AnnotationTool>('select');
  const [annotationStyle, setAnnotationStyle] = useStored<AnnotationStyle>('annotation-style', DEFAULT_ANNOTATION_STYLE, storedAnnotationStyle);
  const [views, setViews] = useState(initialView.views);
  const [activeView, setActiveView] = useState<ViewKind>(initialView.activeView);
  const activeViewRef = useRef(activeView);
  activeViewRef.current = activeView;
  const viewSetters = useMemo(() => {
    const of = <K extends keyof PerView>(key: K) => (next: PerView[K] | ((current: PerView[K]) => PerView[K])) => {
      setViews((current) => {
        const view = activeViewRef.current;
        const value = typeof next === 'function' ? next(current[view][key]) : next;
        return { ...current, [view]: { ...current[view], [key]: value } };
      });
    };
    return { labelMode: of('labelMode'), showFlow: of('showFlow'), showTransfers: of('showTransfers'), showEntityLinks: of('showEntityLinks'), outlines: of('outlines') };
  }, []);
  const { labelMode, showFlow, showTransfers, showEntityLinks, outlines: showEntityOutlines } = views[activeView];
  const { labelMode: setLabelMode, showFlow: setShowFlow, showTransfers: setShowTransfers, showEntityLinks: setShowEntityLinks, outlines: setShowEntityOutlines } = viewSetters;
  const [viewPanels, setViewPanels] = useState(readViewPanels);
  useEffect(() => {
    try {
      localStorage.setItem(VIEW_PANELS_KEY, JSON.stringify(viewPanels));
    } catch {
      return;
    }
  }, [viewPanels]);
  const openViewPanel = useCallback((kind: ViewKind) => {
    setViewPanels((current) => (current.includes(kind) ? current : [...current, kind]));
    dockStore.dispatch({ type: 'activate', id: VIEW_PANEL_ID[kind], reveal: true });
  }, []);
  const closeViewPanel = useCallback((kind: ViewKind) => setViewPanels((current) => current.filter((item) => item !== kind)), []);
  const setViewOption = <K extends keyof PerView>(kind: ViewKind, key: K, value: PerView[K]) => setViews((current) => ({ ...current, [kind]: { ...current[kind], [key]: value } }));
  const [showTaint, setShowTaint] = useState(initialView.showTaint);
  const [autoFetchLabels, setAutoFetchLabels] = useState(initialView.autoFetchLabels);
  const [initialOutlines] = useState(readOutlines);
  const [outlinedEntityIds, setOutlinedEntityIds] = useState<Set<string>>(initialOutlines.ids);
  useEffect(() => {
    try {
      localStorage.setItem(OUTLINES_KEY, JSON.stringify({ all: views.graph.outlines, ids: [...outlinedEntityIds] }));
    } catch {
      return;
    }
  }, [views.graph.outlines, outlinedEntityIds]);
  const [hiddenEntityIds, setHiddenEntityIds] = useStoredSet('hidden-entities');
  const [plainEntityIds, setPlainEntityIds] = useStoredSet('plain-entities');
  const [displayMode, setDisplayMode] = useState<DisplayMode>(initialView.displayMode);
  const [timeline, setTimeline] = useState(initialView.timeline);
  const [entitiesView, setEntitiesView] = useState(initialView.entitiesView);
  const [graphView, setGraphView] = useState(initialView.graphView);
  const [blockStripes, setBlockStripes] = useState(initialView.blockStripes);
  const [blockNumbers, setBlockNumbers] = useState(initialView.blockNumbers);
  const [blockFull, setBlockFull] = useState(initialView.blockFull);
  const [blockUniform, setBlockUniform] = useState(initialView.blockUniform);
  useEffect(() => {
    writeViewSettings({ displayMode, timeline, entitiesView, graphView, blockStripes, blockNumbers, blockFull, blockUniform, views, activeView, showTaint, autoFetchLabels });
  }, [displayMode, timeline, entitiesView, graphView, blockStripes, blockNumbers, blockFull, blockUniform, views, activeView, showTaint, autoFetchLabels]);
  const collapsed = displayMode === 'entities';
  const [relationFocus, setRelationFocus] = useState<{ id: string; pairs: string[] } | null>(null);
  const [relating, setRelating] = useState<{ from: EntityRef; to: EntityRef } | null>(null);
  const [reportMode, setReportMode] = useState<ReportMode | null>(null);
  const [frozen, setFrozen] = useState(false);
  const [stops, setStops] = useState<string[]>([]);
  const [trailShown, setTrailShown] = useStored('trail.shown', true, flag);
  const [trailDims, setTrailDims] = useStored('trail.dims', false, flag);
  const [swapNodes, setSwapNodes] = useStored('swap-nodes.v3', true, flag);
  const [mergeSwaps, setMergeSwaps] = useStored('swap-nodes.merge', true, flag);
  const [openPanels, setOpenPanels] = useState<WorkspacePanel[]>(readOpenPanels);
  const openPanelsRef = useRef(openPanels);
  openPanelsRef.current = openPanels;
  const [monitorOpen, setMonitorOpen] = useState(readMonitorOpen);
  const [tasksOpen, setTasksOpen] = useState(readTasksOpen);
  const [labelTableOpen, setLabelTableOpen] = useState(readLabelTableOpen);
  const [rawGraphOpen, setRawGraphOpen] = useState(readRawGraphOpen);
  useEffect(() => {
    try {
      localStorage.setItem(OPEN_PANELS_KEY, JSON.stringify(openPanels));
      localStorage.setItem(MONITOR_OPEN_KEY, monitorOpen ? '1' : '0');
      localStorage.setItem(TASKS_OPEN_KEY, tasksOpen ? '1' : '0');
      localStorage.setItem(LABEL_TABLE_OPEN_KEY, labelTableOpen ? '1' : '0');
      localStorage.setItem(RAW_GRAPH_OPEN_KEY, rawGraphOpen ? '1' : '0');
    } catch {
      return;
    }
  }, [openPanels, monitorOpen, tasksOpen, labelTableOpen, rawGraphOpen]);
  const pinned = useDockStore(dockStore, selectPinned);
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;
  const [inspectorKept, setInspectorKept] = useState(false);
  const hotkeyActions = useRef<Partial<Record<HotkeyId, () => void>>>({});
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target?.isContentEditable;
      if (event.defaultPrevented || event.repeat) return;
      const actions = hotkeyActions.current;
      const id = findHotkey(event, Object.keys(actions) as HotkeyId[]);
      if (typing && ((id !== 'undo' && id !== 'redo') || !isPlainControl(target))) return;
      const run = id ? actions[id] : undefined;
      if (!run) return;
      event.preventDefault();
      run();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  const isPinned = useCallback((id: string) => pinnedRef.current.includes(id), []);
  const openPanel = useCallback((id: WorkspacePanel) => {
    setOpenPanels((current) => (current.includes(id) ? current : [...current, id]));
    dockStore.dispatch({ type: 'activate', id, reveal: true });
  }, []);
  const showCanvas = useCallback((layout: CanvasKind, on: boolean) => {
    if (layout === 'graph') setGraphView(on);
    else if (layout === 'timeline') setTimeline(on);
    else setEntitiesView(on);
    if (on) dockStore.dispatch({ type: 'activate', id: CANVAS_WINDOW[layout] });
  }, []);
  const closePanel = useCallback((id: WorkspacePanel) => {
    setOpenPanels((current) => current.filter((panel) => panel !== id));
  }, []);
  const dismissPanels = useCallback(() => {
    dockStore.dispatch({ type: 'collapse', ids: openPanelsRef.current });
  }, []);
  const closeUnpinnedPanels = useCallback(() => {
    setOpenPanels((current) => {
      const kept = current.filter((panel) => pinnedRef.current.includes(panel));
      return kept.length === current.length ? current : kept;
    });
  }, []);

  const account = useAccount();
  useAddressForm();
  const tlsLinks = useTlsLinks(chainId, !!account.me);
  const monitor = useMonitor(chainsLoaded && chains.length > 0);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [entityTarget, setEntityTarget] = useState<string | null>(null);
  const [canvas, setCanvas] = useState<CanvasInfo | null>(null);
  const [caseFocus, setCaseFocus] = useState<{ canvas: string; target: string } | null>(null);
  const [shareTarget, setShareTarget] = useState<CanvasInfo | null>(null);
  const [savedPrint, setSavedPrint] = useState<string | null>(null);
  const [, setOpenedVersion] = useState<CanvasVersion | null>(null);
  const [lastAutosave, setLastAutosave] = useState<string | null>(null);
  const [autosaveFailed, setAutosaveFailed] = useState(false);
  const autosavedPrint = useRef<string | null>(null);
  const sessionRestored = useRef(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [publicView, setPublicView] = useState(false);
  const openCase = useCase(publicView ? null : account.me, canvas);
  const contextCanvas = publicView ? null : canvas?.id ?? null;
  const contextWritable = canvas !== null && canEditCanvas(canvas);
  const contextCase = publicView ? null : canvas?.case_id ?? null;
  const [caseRight, setCaseRight] = useState<{ id: string; writable: boolean } | null>(null);
  const contextCaseWritable = contextCase !== null && caseRight?.id === contextCase && caseRight.writable;
  const shownContext = useRef<string | null>(null);
  useEffect(() => {
    const key = `${contextCanvas}|${contextCase}`;
    const moved = canvasContext() !== contextCanvas || shownContext.current !== key;
    shownContext.current = key;
    setCanvasContext(contextCanvas, contextWritable, contextCase, contextCaseWritable);
    if (moved) registryChanged();
  }, [contextCanvas, contextCase, contextCaseWritable, contextWritable]);
  useEffect(() => {
    const data = openCase.data;
    if (!data) return;
    const { info } = data;
    if (info.id === contextCase) setCaseRight({ id: info.id, writable: info.access !== 'view' && info.status !== 'closed' });
    setCanvas((current) => {
      const listed = data.canvases.find((item) => item.id === current?.id);
      return current && listed && listed.frozen !== current.frozen ? { ...current, frozen: listed.frozen } : current;
    });
  }, [contextCase, openCase.data]);
  const [caseScreen, setCaseScreen] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [canvasSearchOpen, setCanvasSearchOpen] = useState(false);
  const [sheetOpen, setSheetOpen] = useState(readTransactionsOpen);
  useEffect(() => {
    try {
      localStorage.setItem(TRANSACTIONS_OPEN_KEY, sheetOpen ? '1' : '0');
    } catch {
      return;
    }
  }, [sheetOpen]);
  const [sheetScope, setSheetScope] = useState<string | null>(null);
  const [sheetLinkScope, setSheetLinkScope] = useState<string | null>(null);
  const openRawTx = useCallback((tx: RawFocus) => {
    setRawFocus({ tx_hash: tx.tx_hash, block_number: tx.chain_block ?? tx.block_number, chain_id: tx.chain_id });
    dockStore.dispatch({ type: 'activate', id: 'rawtx', reveal: true });
  }, []);
  const inspectRaw = useCallback(() => {
    setRawDetails(true);
    dockStore.dispatch({ type: 'activate', id: 'rawnode' });
  }, []);
  useEffect(() => {
    setRawFocus(null);
    setRawDetails(false);
  }, [chainId]);
  const addressForm = useAddressForm();
  const loadStartedAt = useRef(0);

  const graphCanvas = useRef<GraphHandle | null>(null);
  const timelineCanvas = useRef<GraphHandle | null>(null);
  const entitiesCanvas = useRef<GraphHandle | null>(null);
  const canvasHandles: Record<CanvasKind, { current: GraphHandle | null }> = { graph: graphCanvas, timeline: timelineCanvas, entities: entitiesCanvas };
  const focusedCanvas = useRef<CanvasKind>('graph');
  const openWindowsRef = useRef<string[]>([]);
  const copyHandles = useRef(new Map<string, { current: GraphHandle | null }>());
  const focusedCopy = useRef(1);
  const copyHandle = (id: string, copy: number) => {
    const key = `${id}~${copy}`;
    const known = copyHandles.current.get(key);
    if (known) return known;
    const created: { current: GraphHandle | null } = { current: null };
    copyHandles.current.set(key, created);
    return created;
  };
  const graph = useMemo(() => {
    const handleOf = (layout: CanvasKind) => canvasHandles[layout].current;
    const shown = (layout: CanvasKind) => isShown(dockStore.getState(), new Set(openWindowsRef.current), CANVAS_WINDOW[layout]);
    const order = (): CanvasKind[] => [focusedCanvas.current, ...CANVAS_KINDS.filter((layout) => layout !== focusedCanvas.current)];
    const eachCopy = (run: (handle: GraphHandle) => void) => {
      for (const [key, handle] of copyHandles.current) {
        if (handle.current && isShown(dockStore.getState(), new Set(openWindowsRef.current), key)) run(handle.current);
      }
    };
    const primary = () => {
      const copy = `${CANVAS_WINDOW[focusedCanvas.current]}~${focusedCopy.current}`;
      const own = copyHandles.current.get(copy)?.current;
      if (own && isShown(dockStore.getState(), new Set(openWindowsRef.current), copy)) return own;
      const layouts = order();
      const visible = layouts.find((layout) => shown(layout) && handleOf(layout));
      return visible ? handleOf(visible) : layouts.map(handleOf).find((handle) => handle) ?? null;
    };
    const current: GraphHandle = {
      fit: () => primary()?.fit(),
      zoomBy: (factor) => primary()?.zoomBy(factor),
      centerOn: (id) => {
        for (const layout of CANVAS_KINDS) if (shown(layout)) handleOf(layout)?.centerOn(id);
        rawGraphCanvas.current?.centerOn(id);
        eachCopy((handle) => handle.centerOn(id));
      },
      frame: (ids) => primary()?.frame(ids),
      reheat: () => {
        graphCanvas.current?.reheat();
        entitiesCanvas.current?.reheat();
      },
      unpinAll: () => {
        for (const layout of CANVAS_KINDS) handleOf(layout)?.unpinAll();
      },
      place: (places) => primary()?.place(places),
      exportPng: (filename) => primary()?.exportPng(filename),
      snapshot: (keep) => (graphCanvas.current ?? timelineCanvas.current)?.snapshot(keep) ?? null,
    };
    return { current };
  }, []);
  const modelRef = useRef<GraphModel>(EMPTY_MODEL);
  const requestId = useRef(0);
  const inFlight = useRef<AbortController | null>(null);
  const snapped = useRef(false);
  const buildingFrom = useRef(false);
  const restored = useRef<Map<string, NodePosition> | null>(null);
  const runAfterLoad = useRef(false);
  const openedFromUrl = useRef(false);

  const chain = useMemo(
    () => chains.find((candidate) => candidate.chain_id === chainId) ?? null,
    [chains, chainId],
  );

  const refreshChains = useCallback(async () => {
    try {
      const next = await fetchChains();
      const ordered = [...next.chains].sort(chainOrder(next.default_chain));
      rememberChains(ordered);
      setChains(ordered);
      setDefaultChain(next.default_chain);
      setChainId((current) => {
        if (current !== null && ordered.some((candidate) => candidate.chain_id === current)) return current;
        const stored = readStoredChain();
        const picked = ordered.find((candidate) => candidate.chain_id === stored)
          ?? ordered.find((candidate) => candidate.chain_id === next.default_chain)
          ?? ordered[0];
        setActiveChain(picked ?? null);
        return picked?.chain_id ?? null;
      });
    } catch {
      setChains([]);
    } finally {
      setChainsLoaded(true);
    }
  }, []);

  useEffect(() => {
    void refreshChains();
  }, [refreshChains]);

  const limits = useMemo(
    () => ({
      maxDepth: coverage?.limits.max_depth ?? FALLBACK_LIMITS.maxDepth,
      maxRoots: coverage?.limits.max_roots ?? FALLBACK_LIMITS.maxRoots,
      maxBlocks: coverage?.limits.max_blocks ?? FALLBACK_LIMITS.maxBlocks,
    }),
    [coverage],
  );

  const blockLimits = useMemo<BlockLimits>(
    () => ({ head: coverage?.chain_head ?? null, maxBlocks: limits.maxBlocks }),
    [coverage?.chain_head, limits.maxBlocks],
  );


  useEffect(() => {
    setPalette(readPalette());
  }, [theme]);
  useEffect(() => { localStorage.setItem(ANNOTATIONS_KEY, JSON.stringify(annotations)); }, [annotations]);

  const laggingFilters = useDeferredValue(filterState);
  const restoredFilters = useRef<GraphFilters | null>(null);
  const deferredFilters = restoredFilters.current === filterState ? filterState : laggingFilters;
  const filters = useMemo<GraphFilters>(() => ({ ...deferredFilters, focus: '' }), [deferredFilters]);
  const hidden = useMemo(() => hiddenSets(removedNodeIds, hiddenTxs, groups), [groups, hiddenTxs, removedNodeIds]);
  const [passages, setPassages] = useState<Passage[]>([]);
  const [seekingBridges, setSeekingBridges] = useState(false);
  const seenBridges = useRef(new Set<string>());
  const responseRef = useRef(response);
  responseRef.current = response;
  const bridgeKey = useMemo(() => touchKey(response), [response]);
  useEffect(() => {
    const graph = responseRef.current;
    if (!graph || bridgeKey === '' || chainId === null || publicView) {
      setPassages([]);
      setSeekingBridges(false);
      return;
    }
    const controller = new AbortController();
    setSeekingBridges(true);
    fetchPassages(graph, chainId, controller.signal)
      .then((found) => {
        if (controller.signal.aborted) return;
        setPassages(found);
        setSeekingBridges(false);
      })
      .catch((cause) => {
        if (controller.signal.aborted) return;
        setSeekingBridges(false);
        setNotice(`Bridges are not looked up: ${cause instanceof Error ? cause.message : String(cause)}`);
      });
    return () => controller.abort();
  }, [bridgeKey, chainId, publicView]);
  const bridgeLayer = useMemo(() => (response ? passageLayer(response, passages, chainId ?? 1) : null), [chainId, passages, response]);
  const bridgeItems = useMemo(() => summarize(bridgeLayer, passages, chainId ?? 1), [bridgeLayer, chainId, passages]);
  useEffect(() => {
    const fresh = bridgeItems.filter((item) => !seenBridges.current.has(item.id));
    for (const item of fresh) seenBridges.current.add(item.id);
    if (fresh.some((item) => [item.from, item.to].some((party) => party !== null && isRemotePlace(party)))) setAllNetworks(true);
  }, [bridgeItems]);
  const shownResponse = useMemo(() => {
    if (!response) return showTaint ? foldCrossed(taintLayer) : null;
    const stitched = mergeGraphs(withoutTaint(response), bridgeLayer) ?? response;
    if (!showTaint) return foldCrossed(stitched);
    return foldCrossed(mergeGraphs({ ...stitched, taint: response.taint, crossings: [...response.crossings ?? [], ...stitched.crossings ?? []] }, taintLayer));
  }, [bridgeLayer, response, showTaint, taintLayer]);
  const labelDisplay = useLabelDisplay();
  setDisplayChain(chainId);
  setFiatChain(chainId);
  const plainResponse = useMemo(
    () => (shownResponse ? applyLabelDisplay(shownResponse, chainId) : null),
    [chainId, labelDisplay, shownResponse],
  );
  const wholeResponse = useMemo(() => (plainResponse && swapNodes ? foldSwaps(plainResponse, mergeSwaps) : plainResponse), [mergeSwaps, plainResponse, swapNodes]);
  const folding = wholeResponse !== plainResponse;
  const trail = useMemo(() => findTrail(wholeResponse, stops), [stops, wholeResponse]);
  const forced = trailShown ? trail : null;
  const visibleResponse = useMemo(
    () => (wholeResponse ? withoutTxs(wholeResponse, hidden.txs) : null),
    [hidden.txs, wholeResponse],
  );
  const visibleEdges = useMemo(
    () => (!visibleResponse ? NO_EDGES : folding && plainResponse ? [...visibleResponse.edges, ...plainResponse.edges] : visibleResponse.edges),
    [folding, plainResponse, visibleResponse],
  );
  const chainEdges = useMemo(
    () => (plainResponse ? withoutTxs(plainResponse, hidden.txs).edges : NO_EDGES),
    [hidden.txs, plainResponse],
  );
  useFiatRequest(chainId, visibleEdges);
  const judge = useFiatFloor(chainId, visibleEdges, filters.minFiat);
  const profileCurrency = account.me?.currency ?? null;
  useEffect(() => {
    if (profileCurrency) setFiatSettings({ currency: profileCurrency });
  }, [profileCurrency]);
  const rawModel = useMemo(() => {
    if (!visibleResponse) return EMPTY_MODEL;
    const previous = restored.current ?? (modelRef.current.nodes.length > 0 ? positionsOf(modelRef.current) : undefined);
    return buildGraph(visibleResponse, filters, forced ? placeTrail(previous, forced.order) : previous, judge, forced);
  }, [visibleResponse, filters, judge, forced, restoredLayoutVersion]);

  useEffect(() => {
    if (rawModel.nodes.length > 0 && (response || roots.length === 0)) restored.current = null;
  }, [rawModel, response, roots.length]);
  const graphBlocks = useMemo(() => new Map(rawModel.links.flatMap((link) => link.txs.map((tx) => [tx.tx_hash, tx.block_number] as const))), [rawModel]);
  const graphHashes = useMemo(() => [...graphBlocks.keys()], [graphBlocks]);
  const addressModel = useMemo(() => withoutNodes(rawModel, hidden.nodes, forced), [rawModel, hidden.nodes, forced]);
  const entityAddresses = useMemo(() => addressModel.nodes.map((node) => node.id).filter(isAddressNode), [addressModel]);
  const graphEntities = useGraphEntities(chainId, entityAddresses, !!account.me && !publicView);
  const entityMembers = useMemo(() => {
    const map = new Map<string, string[]>();
    for (const graph of graphEntities.data?.entities ?? []) {
      const ids = graph.members
        .map((member) => parseAddressInput(member.address) ?? member.address.toLowerCase())
        .filter((id) => addressModel.byId.has(id));
      if (ids.length > 0) map.set(graph.entity.id, [...new Set(ids)]);
    }
    return map;
  }, [addressModel, graphEntities.data]);
  const nodeEntities = useMemo(() => {
    const map = new Map<string, GraphEntity[]>();
    for (const graph of graphEntities.data?.entities ?? []) {
      if (collapsed) {
        map.set(entityNodeId(graph.entity.id), [graph]);
        continue;
      }
      for (const id of entityMembers.get(graph.entity.id) ?? []) map.set(id, [...(map.get(id) ?? []), graph]);
    }
    return map;
  }, [displayMode, entityMembers, graphEntities.data]);
  const entityHiddenNodes = useMemo(() => {
    const ids = new Set<string>();
    for (const entityId of hiddenEntityIds) for (const id of entityMembers.get(entityId) ?? []) ids.add(id);
    return ids;
  }, [entityMembers, hiddenEntityIds]);
  const rawRemoved = useMemo(() => new Set([...hidden.nodes, ...entityHiddenNodes].filter((id) => !forced?.nodes.has(id))), [hidden.nodes, entityHiddenNodes, forced]);
  const shownAddressModel = useMemo(
    () => (entityHiddenNodes.size > 0 ? withoutNodes(addressModel, entityHiddenNodes, forced) : addressModel),
    [addressModel, entityHiddenNodes, forced],
  );
  const model = useMemo(
    () => (collapsed ? collapseByEntity(shownAddressModel, graphEntities.owner) : shownAddressModel),
    [shownAddressModel, collapsed, graphEntities.owner],
  );
  const plainShown = useCallback(() => {
    if (!folding || !plainResponse) return shownAddressModel;
    const path = trailShown ? findTrail(plainResponse, stops) : null;
    const built = buildGraph(withoutTxs(plainResponse, hidden.txs), filters, positionsOf(shownAddressModel), judge, path);
    return withoutNodes(built, new Set([...hidden.nodes, ...entityHiddenNodes]), path);
  }, [entityHiddenNodes, filters, folding, hidden.nodes, hidden.txs, judge, plainResponse, shownAddressModel, stops, trailShown]);
  const plainAddressModel = useMemo(() => (timeline || reportMode ? plainShown() : shownAddressModel), [plainShown, reportMode, shownAddressModel, timeline]);
  const plainOf = useCallback(
    (addresses: GraphModel) => (addresses === shownAddressModel ? model : collapsed ? collapseByEntity(addresses, graphEntities.owner) : addresses),
    [collapsed, graphEntities.owner, model, shownAddressModel],
  );
  const plainModel = useMemo(() => plainOf(plainAddressModel), [plainAddressModel, plainOf]);
  const trailAlias = useCallback((id: string) => {
    const owner = collapsed ? graphEntities.owner.get(id) : undefined;
    return owner ? entityNodeId(owner.id) : id;
  }, [collapsed, graphEntities.owner]);
  const pathMarks = useMemo(() => (forced ? trailMarks(forced, trailAlias) : null), [forced, trailAlias]);
  const entitiesAvailable = !!account.me && !publicView && !!account.config?.enabled;
  const entitiesShown = entitiesView && entitiesAvailable;
  const entitiesNodes = useRef<ReadonlyMap<string, GraphModel['nodes'][number]>>(new Map());
  const savedEntities = useRef<ReadonlyMap<string, SavedPosition>>(new Map());
  const entityView = useEntityViewSettings(chainId);
  const linkTool = entityView.relate;
  const clickedBefore = useRef(selectedIds);
  const entitiesDragged = useRef(new Map<string, GraphModel['nodes'][number]>());
  const entityExtras = useMemo(() => {
    const ids = new Set(entityView.kept);
    if (entityView.unowned) for (const node of shownAddressModel.nodes) ids.add(node.id);
    if (entityView.neighbors) {
      for (const id of graphEntities.owner.keys()) for (const near of shownAddressModel.neighbors.get(id) ?? []) ids.add(near);
    }
    return ids;
  }, [entityView.kept, entityView.neighbors, entityView.unowned, graphEntities.owner, shownAddressModel]);
  const [peek, setPeek] = useState<string[]>(NO_PEEK);
  const peekRef = useRef<string[]>(NO_PEEK);
  peekRef.current = entityView.hover ? peek : NO_PEEK;
  const peekPending = useRef<{ id: string; timer: number } | null>(null);
  const peekSource = useRef(shownAddressModel);
  peekSource.current = shownAddressModel;
  const peekInput = useRef<{ shown: GraphModel; owner: unknown; extras: unknown; peek: string } | null>(null);
  const entitiesSteady = useRef(false);
  const probeEntities = useCallback((id: string | null, at: { x: number; y: number } | null, zoom: number, pressed = false) => {
    const pending = peekPending.current;
    if (pending && (pressed || pending.id !== id)) {
      window.clearTimeout(pending.timer);
      peekPending.current = null;
    }
    if (pressed) return;
    const trail = peekRef.current;
    const near = trail.filter((focus) => focus === id || (at !== null && !strayed(entitiesNodes.current, peekSource.current, focus, at, zoom)));
    if (near.length < trail.length) setPeek(near.length > 0 ? near : NO_PEEK);
    if (id === null) return;
    const grow = () => setPeek((current) => [...current.filter((item) => item !== id), id].slice(-PEEK_TRAIL));
    if (trail.length === 0) {
      grow();
      return;
    }
    if (id !== trail[trail.length - 1] && !peekPending.current) {
      peekPending.current = { id, timer: window.setTimeout(() => { peekPending.current = null; grow(); }, 180) };
    }
  }, []);
  useEffect(() => {
    entitiesDragged.current.clear();
  }, [chainId]);
  useEffect(() => {
    setPeek(NO_PEEK);
  }, [chainId, entityView.hover]);
  useEffect(() => {
    if (chainId === null) return;
    const known = new Set(entityView.held);
    entityView.setHeld([...selectedIds].filter((id) => !isEntityNode(id) && (known.has(id) || (entitiesShown && entitiesNodes.current.has(id)))).sort());
    if (selectedIds.size === 0) entityView.setRoute([]);
    const before = clickedBefore.current;
    clickedBefore.current = selectedIds;
    const added = [...selectedIds].filter((id) => !before.has(id));
    if (selectedIds.size === 0 || !entityView.click) entityView.setOpened([]);
    else if (added.length === 1 && !isEntityNode(added[0]) && entitiesShown && entitiesNodes.current.has(added[0])) {
      entityView.setOpened([...entityView.opened.filter((id) => id !== added[0]), added[0]]);
    }
  }, [chainId, selectedIds]);
  const entitiesModel = useMemo(() => {
    if (!entitiesShown) return EMPTY_MODEL;
    const trail = [...new Set([...(entityView.click ? entityView.opened : NO_PEEK), ...(entityView.hover ? peek : NO_PEEK)])];
    const trailKey = `${trail.join()}|${entityView.held.join()}|${entityView.route.join()}|${forced?.order.join() ?? ''}`;
    const was = peekInput.current;
    peekInput.current = { shown: shownAddressModel, owner: graphEntities.owner, extras: entityExtras, peek: trailKey };
    const revealed = new Set([...trail.flatMap((id) => peekedIds(shownAddressModel, id)), ...entityView.held, ...entityView.route, ...(forced?.nodes ?? [])]);
    for (const node of shownAddressModel.nodes) {
      if (node.kind !== 'swap') continue;
      const parties = [...(shownAddressModel.neighbors.get(node.id) ?? [])];
      if (!parties.some((id) => graphEntities.owner.has(id) || entityExtras.has(id))) continue;
      for (const id of [node.id, ...parties]) revealed.add(id);
    }
    const outside = shownAddressModel.nodes.filter((node) => !graphEntities.owner.has(node.id) && !entityExtras.has(node.id) && !revealed.has(node.id));
    const members = withoutNodes(shownAddressModel, new Set(outside.map((node) => node.id)));
    const sameGraph = !!was && was.shown === shownAddressModel && was.owner === graphEntities.owner && entitiesNodes.current.size > 0;
    const graft = sameGraph && was.extras !== entityExtras && members.nodes.every((node) => Number.isFinite(node.x) && Number.isFinite(node.y));
    if (!sameGraph) entitiesSteady.current = false;
    else if (was.extras !== entityExtras) entitiesSteady.current = graft;
    else if (was.peek !== trailKey) entitiesSteady.current = true;
    for (const [id, node] of entitiesNodes.current) {
      if (node.fx === undefined || node.fx === null) entitiesDragged.current.delete(id);
      else entitiesDragged.current.set(id, node);
    }
    const seeds = new Map([...entitiesDragged.current, ...entitiesNodes.current]);
    let recalled = 0;
    for (const node of members.nodes) {
      const saved = seeds.has(node.id) ? undefined : savedEntities.current.get(node.id);
      if (!saved) continue;
      seeds.set(node.id, { ...node, x: saved.x, y: saved.y, fx: saved.pinned ? saved.x : null, fy: saved.pinned ? saved.y : null });
      recalled += 1;
    }
    if (!sameGraph && recalled > 0 && recalled === members.nodes.length) entitiesSteady.current = true;
    const ringed = trail.reduce<ReadonlyMap<string, GraphModel['nodes'][number]>>((known, id) => ringAround(known, members, id, new Set(peekedIds(shownAddressModel, id))), placeRoute(placeRoute(seeds, members, entityView.route), members, forced?.order ?? NO_PEEK));
    return detachedModel(members, graft ? graftAround(ringed, members) : ringed);
  }, [entitiesShown, shownAddressModel, graphEntities.owner, entityExtras, entityView.click, entityView.hover, entityView.held, entityView.opened, entityView.route, forced, peek]);
  useLayoutEffect(() => {
    if (!entitiesShown) return;
    entitiesNodes.current = entitiesModel.byId;
    if (![...savedEntities.current.keys()].some((id) => entitiesModel.byId.has(id))) return;
    savedEntities.current = new Map([...savedEntities.current].filter(([id]) => !entitiesModel.byId.has(id)));
  }, [entitiesModel, entitiesShown]);
  const bridges = useMemo(() => bridgesOf([shownAddressModel, model], [nodeEntities]), [model, nodeEntities, shownAddressModel]);
  const shownBridgeLinks = useMemo(() => bridgeLinks(model, bridges), [bridges, model]);
  const [entitiesTarget, setEntitiesTarget] = useState<string[] | null>(null);
  useEffect(() => {
    if (!entitiesTarget || !entitiesTarget.every((id) => entitiesModel.byId.has(id))) return;
    entitiesCanvas.current?.frame(entitiesTarget);
    setEntitiesTarget(null);
  }, [entitiesModel, entitiesTarget]);
  const revealInEntities = (id: string) => {
    if (!entitiesShown) return;
    const entityId = entityIdOf(id);
    if (entityId) {
      setEntitiesTarget((entityMembers.get(entityId) ?? []).filter((member) => shownAddressModel.byId.has(member)));
      return;
    }
    const route = routeTo(shownAddressModel, id, graphEntities.owner.keys());
    entityView.setRoute(route ?? [id]);
    setEntitiesTarget(route ?? [id]);
    if (!route && graphEntities.owner.size > 0) setNotice('No path from any entity to this address on the graph');
  };
  const resolveFocus = useCallback((id: string): readonly string[] => {
    const entityId = entityIdOf(id);
    if (entityId) return entityMembers.get(entityId) ?? [];
    const owner = graphEntities.owner.get(id);
    return owner ? [entityNodeId(owner.id)] : [];
  }, [entityMembers, graphEntities.owner]);
  const entitiesInfo = useMemo(() => {
    const map = new Map<string, GraphEntity[]>();
    for (const graph of graphEntities.data?.entities ?? []) {
      for (const id of entityMembers.get(graph.entity.id) ?? []) map.set(id, [...(map.get(id) ?? []), graph]);
    }
    return map;
  }, [entityMembers, graphEntities.data]);
  const timelineNodes = useRef<ReadonlyMap<string, GraphModel['nodes'][number]>>(new Map());
  const timelineModel = useMemo(() => {
    if (!timeline) return EMPTY_MODEL;
    const next = detachedModel(plainModel, timelineNodes.current);
    return next;
  }, [plainModel, timeline]);
  useLayoutEffect(() => {
    if (timeline) timelineNodes.current = timelineModel.byId;
  }, [timeline, timelineModel]);
  const entityColor = useMemo(() => {
    const taken: GraphGroup[] = [];
    const map = new Map<string, string>();
    for (const graph of graphEntities.data?.entities ?? []) {
      const color = nextGroupColor(taken);
      taken.push({ id: graph.entity.id, name: graph.entity.name, color, nodes: [], txs: [], hidden: false });
      map.set(graph.entity.id, color);
    }
    return map;
  }, [graphEntities.data]);
  const entityNodeColors = useMemo(() => {
    const map = new Map<string, string[]>();
    if (publicView) return map;
    for (const [entityId, members] of entityMembers) {
      const color = entityColor.get(entityId);
      if (!color || plainEntityIds.has(entityId)) continue;
      map.set(entityNodeId(entityId), [color]);
      for (const id of members) map.set(id, [...(map.get(id) ?? []), color]);
    }
    return map;
  }, [entityColor, entityMembers, plainEntityIds, publicView]);
  const outlinesOf = useCallback((wanted: (entityId: string) => boolean): GraphGroup[] => {
    const out: GraphGroup[] = [];
    for (const graph of graphEntities.data?.entities ?? []) {
      if (plainEntityIds.has(graph.entity.id) || !wanted(graph.entity.id)) continue;
      const nodes = (entityMembers.get(graph.entity.id) ?? []).filter((id) => !entityHiddenNodes.has(id));
      if (nodes.length === 0) continue;
      out.push({
        id: entityNodeId(graph.entity.id),
        name: graph.entity.name,
        color: entityColor.get(graph.entity.id) ?? nextGroupColor(out),
        nodes,
        txs: [],
        hidden: false,
      });
    }
    return out;
  }, [entityColor, entityHiddenNodes, entityMembers, graphEntities.data, plainEntityIds]);
  const groupsFor = useCallback((all: boolean): GraphGroup[] => {
    if (publicView) return groups;
    const found = outlinesOf((id) => all || outlinedEntityIds.has(id));
    return found.length > 0 ? [...groups, ...found] : groups;
  }, [groups, outlinedEntityIds, outlinesOf, publicView]);
  const graphGroups = useMemo(() => (collapsed ? groups : groupsFor(views.graph.outlines)), [collapsed, groups, groupsFor, views.graph.outlines]);
  const timelineGroups = useMemo(() => (collapsed ? groups : groupsFor(views.timeline.outlines)), [collapsed, groups, groupsFor, views.timeline.outlines]);
  const rawGroups = useMemo(() => groupsFor(views.rawgraph.outlines), [groupsFor, views.rawgraph.outlines]);
  const entitiesGroups = useMemo(
    () => (entitiesShown ? outlinesOf((id) => views.entities.outlines || outlinedEntityIds.has(id)) : NO_GROUPS),
    [entitiesShown, outlinedEntityIds, outlinesOf, views.entities.outlines],
  );
  const toggleEntityOutline = useCallback((id: string) => {
    setOutlinedEntityIds((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
  const toggleEntityPlain = useCallback((id: string) => {
    setPlainEntityIds((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, [setPlainEntityIds]);
  const toggleEntityHidden = useCallback((id: string) => {
    setHiddenEntityIds((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
  const entityFromGroup = useCallback(async (group: GraphGroup) => {
    if (chainId === null || !account.me) return;
    const addresses = group.nodes.filter(isAddressNode);
    if (addresses.length === 0) return;
    try {
      const provenance = { method: 'manual' as const, confidence: 0.6, evidence: `Canvas group "${group.name}"` };
      const request = (part: string[]) => part.map((address) => ({ chain: chainId, address, role: 'unknown' as const }));
      const created = await registryApi.createEntity({
        scope: { kind: 'user' },
        kind: 'unknown_actor',
        name: group.name,
        addresses: request(addresses.slice(0, ENTITY_BATCH)),
        provenance,
      });
      let failed = created.addresses.failed.length;
      for (let start = ENTITY_BATCH; start < addresses.length; start += ENTITY_BATCH) {
        const batch = await registryApi.addEntityAddresses(created.id, { addresses: request(addresses.slice(start, start + ENTITY_BATCH)), provenance });
        failed += batch.failed.length;
      }
      registryChanged();
      setNotice(failed > 0
        ? `Entity ${created.name} created, ${failed} of ${addresses.length} addresses failed`
        : `Entity ${created.name} created from ${addresses.length} addresses`);
    } catch (cause) {
      setNotice(cause instanceof Error ? cause.message : String(cause));
    }
  }, [account.me, chainId]);
  const entityRefOf = useCallback((nodeId: string): EntityRef | null => {
    const id = entityIdOf(nodeId) ?? graphEntities.owner.get(nodeId)?.id ?? null;
    if (!id) return null;
    return graphEntities.data?.entities.find((graph) => graph.entity.id === id)?.entity ?? null;
  }, [graphEntities.data, graphEntities.owner]);
  const connectEntities = useCallback((from: string, to: string) => {
    const a = entityRefOf(from);
    const b = entityRefOf(to);
    if (!a || !b) {
      setNotice('Both ends of a relation must be entities. Attribute the addresses first.');
      return;
    }
    if (a.id === b.id) return;
    setRelating({ from: a, to: b });
  }, [entityRefOf]);
  const relationLinks = useCallback((anchor: (entityId: string) => string | null): CanvasEntityLink[] => {
    if (!graphEntities.data) return [];
    const bundles = new Map<string, CanvasEntityLink>();
    for (const link of graphEntities.data.links) {
      if (link.kind !== 'relation') continue;
      const from = anchor(link.from);
      const to = anchor(link.to);
      if (!from || !to || from === to) continue;
      const key = from < to ? `${from}|${to}` : `${to}|${from}`;
      const line = link.label;
      const pair = pairKey(link.from, link.to);
      const known = bundles.get(key);
      if (known) {
        if (!known.lines.includes(line)) known.lines.push(line);
        if (!known.pairs.includes(pair)) known.pairs.push(pair);
        known.relation = true;
      } else {
        bundles.set(key, { id: key, from, to, lines: [line], relation: true, pairs: [pair] });
      }
    }
    return [...bundles.values()];
  }, [graphEntities.data]);
  const busiestMember = useCallback((entityId: string, shown: GraphModel): string | null => {
    const members = (entityMembers.get(entityId) ?? []).filter((id) => shown.byId.has(id));
    if (members.length === 0) return null;
    return members.reduce((best, id) => ((shown.byId.get(id)?.degree ?? 0) > (shown.byId.get(best)?.degree ?? 0) ? id : best));
  }, [entityMembers]);
  const canvasEntityLinks = useMemo<CanvasEntityLink[]>(() => {
    if (publicView) return [];
    return relationLinks((entityId) => {
      if (collapsed) {
        const id = entityNodeId(entityId);
        return model.byId.has(id) ? id : null;
      }
      return busiestMember(entityId, model);
    });
  }, [busiestMember, collapsed, model, publicView, relationLinks]);
  const entitiesLinks = useMemo<CanvasEntityLink[]>(
    () => relationLinks((entityId) => busiestMember(entityId, entitiesModel)),
    [busiestMember, entitiesModel, relationLinks],
  );
  const focusedRelations = useMemo(() => {
    if (!relationFocus) return [];
    const found = new Map<string, Relation>();
    for (const graph of graphEntities.data?.entities ?? []) {
      for (const relation of graph.relations) {
        if (relationFocus.pairs.includes(pairKey(relation.from.id, relation.to.id))) found.set(relation.id, relation);
      }
    }
    return [...found.values()];
  }, [graphEntities.data, relationFocus]);
  useEffect(() => {
    setRelationFocus(null);
  }, [chainId]);
  const nodeLabels = useMemo(() => new Map(
    model.nodes.map((node) => [node.id, truncateCanvasLabel(getNodeDisplayName(node))] as const),
  ), [model]);
  const entitiesLabels = useMemo(() => new Map(
    entitiesModel.nodes.map((node) => [node.id, truncateCanvasLabel(getNodeDisplayName(node))] as const),
  ), [entitiesModel]);

  useEffect(() => {
    modelRef.current = model;
  }, [model]);

  useEffect(() => {
    if (model.nodes.length === 0 && entitiesModel.nodes.length === 0) return;
    const known = (id: string) => model.byId.has(id) || entitiesModel.byId.has(id) || rawKnown.nodes.has(id);
    if (selectedId && !known(selectedId)) setSelectedId(null);
    setSelectedIds((current) => {
      const next = new Set([...current].filter(known));
      return next.size === current.size ? current : next;
    });
    setSelectedLinkIds((current) => {
      if (current.size === 0) return current;
      const live = new Set([...[...model.links, ...entitiesModel.links].map((link) => link.id), ...rawKnown.links]);
      const next = new Set([...current].filter((id) => live.has(id)));
      return next.size === current.size ? current : next;
    });
    if (sheetScope && !model.byId.has(sheetScope)) setSheetScope(null);
  }, [entitiesModel, model, rawKnown, selectedId, sheetScope]);
  useEffect(() => {
    if (selectedIds.size === 0 && selectedLinkIds.size === 0) setRawDetails(false);
  }, [selectedIds, selectedLinkIds]);

  useEffect(() => {
    writeCanvasState({
      selected: [...selectedIds],
      selectedLinks: [...selectedLinkIds],
      markedNodes: [...marked.nodes],
      markedLinks: [...marked.links],
      traceMode,
    });
  }, [marked, selectedIds, selectedLinkIds, traceMode]);

  const searchHits = useMemo(() => searchNodes(model, search), [search, model]);
  const searchMatches = useMemo(() => new Set(searchHits.map((hit) => hit.node.id)), [searchHits]);

  const focusResult = useMemo(() => focusSets(model, focus, {
    roots: new Set(roots.map((root) => root.address.toLowerCase())),
    selected: selectedIds,
    grouped: new Set(groups.filter((group) => !group.hidden).flatMap((group) => group.nodes)),
    searchMatches,
    dimmed,
  }), [dimmed, focus, groups, model, roots, searchMatches, selectedIds]);
  const fadeFor = useCallback((target: GraphModel, selected: Set<string>, selectedLinks: Set<string>, markedLinks: Set<string>) => {
    const focused = focusSets(target, focus, {
      roots: new Set(roots.map((root) => root.address.toLowerCase())),
      selected,
      grouped: new Set(groups.filter((group) => !group.hidden).flatMap((group) => group.nodes)),
      searchMatches,
      dimmed,
    });
    const selection = selectionFocus(target, selected, selectedLinks);
    if (pathMarks && trailDims && target.nodes.some((node) => pathMarks.nodes.has(node.id))) {
      return {
        nodes: new Set([...pathMarks.nodes, ...(selection?.nodes ?? [])]),
        links: new Set([...pathMarks.links, ...(selection?.links ?? [])]),
        opacity: 1 - DIM,
        blur: 0,
      };
    }
    if (focused) return { nodes: focused.nodes, links: focused.links, opacity: 1 - DIM, blur: 0 };
    const tracing = traceMode && hasMarks && (target.nodes.some((node) => marked.nodes.has(node.id)) || target.links.some((link) => markedLinks.has(link.id)));
    if (!tracing && !selection) return null;
    const nodes = new Set<string>(selection?.nodes ?? []);
    const links = new Set<string>(selection?.links ?? []);
    if (tracing) {
      for (const id of marked.nodes) nodes.add(id);
      for (const id of markedLinks) links.add(id);
      for (const link of target.links) {
        if (!markedLinks.has(link.id)) continue;
        nodes.add(link.source.id);
        nodes.add(link.target.id);
      }
    }
    return { nodes, links, opacity: 1 - DIM, blur: 0 };
  }, [dimmed, focus, groups, hasMarks, marked.nodes, pathMarks, roots, searchMatches, traceMode, trailDims]);
  const shownMarks = useMemo(() => {
    if (!pathMarks) return hasMarks ? marked : null;
    return { nodes: new Set([...marked.nodes, ...pathMarks.nodes]), links: new Set([...marked.links, ...pathMarks.links]) };
  }, [hasMarks, marked, pathMarks]);
  const fade = useMemo(() => fadeFor(model, selectedIds, selectedLinkIds, marked.links), [fadeFor, marked.links, model, selectedIds, selectedLinkIds]);
  const entitiesFade = useMemo(() => {
    const base = fadeFor(entitiesModel, selectedIds, selectedLinkIds, marked.links);
    const route = entityView.route;
    if (!base || route.length < 2) return base;
    const nodes = new Set([...base.nodes, ...route]);
    const links = new Set(base.links);
    const steps = new Set(route.slice(1).map((id, index) => pairKey(route[index], id)));
    for (const link of entitiesModel.links) if (steps.has(pairKey(link.source.id, link.target.id))) links.add(link.id);
    return { ...base, nodes, links };
  }, [entitiesModel, entityView.route, fadeFor, marked.links, selectedIds, selectedLinkIds]);

  const changeFocus = useCallback((next: FocusSettings) => {
    setFocus(next);
    writeFocus(next);
  }, []);

  const dimNodes = useCallback((ids: string[], faded: boolean) => {
    setDimmed((current) => {
      const next = new Set(current);
      for (const id of ids) {
        if (faded) next.add(id);
        else next.delete(id);
      }
      return next;
    });
    if (faded) {
      setFocus((current) => {
        const next = { ...current, enabled: true, scope: 'chosen' as const };
        writeFocus(next);
        return next;
      });
    }
  }, []);

  const filterActivity = useMemo(
    () => getFilterActivity(filterState, search),
    [filterState, search],
  );
  const resetFilters = useCallback(() => {
    setFilterState(DEFAULT_FILTERS);
    setSearch('');
  }, []);

  const run = useCallback(
    async (confirmRpc = false, requestedRoots = roots, requestedScope: GraphScope = scope, requestedRanges = ranges): Promise<GraphResponse | null> => {
      const sweep = requestedScope === 'blocks';
      if (!sweep && requestedRoots.length === 0) return null;
      if (requestedScope !== scope) setScope(requestedScope);
      const id = (requestId.current += 1);
      if (!confirmRpc) importFollowUp.current = null;
      inFlight.current?.abort();
      const controller = new AbortController();
      inFlight.current = controller;
      setError(null);
      setPending(null);
      waitingTrace.current = null;
      setBuildFeedback(null);
      dismissPanels();
      if (!confirmRpc) {
        setLoadRun({ quiet: quietLoad.current });
        quietLoad.current = false;
      }
      setLoading(true);
      loadStartedAt.current = Date.now();

      const asked = requestedRanges === ranges ? selection : requestedRanges[requestedRanges.length - 1] ?? selection;
      const query = {
        chain: chainId ?? undefined,
        scope: sweep ? 'blocks' as const : 'roots' as const,
        roots: requestedRoots,
        from_block: Math.min(asked.from, asked.to),
        to_block: Math.max(asked.from, asked.to),
        ranges: requestedRanges.map((range) => ({
          from_block: Math.min(range.from, range.to),
          to_block: Math.max(range.from, range.to),
          source: range.source ?? 'auto',
          exact: range.exact ?? false,
        })),
      };
      if (!confirmRpc) confirmedChains.current.clear();
      else if (askingChain.current !== null) confirmedChains.current.add(askingChain.current);
      try {
        const { graph: payload, failed } = await fetchCanvasGraph(query, confirmedChains.current, controller.signal);
        if (requestId.current !== id) return null;
        if (failed.length > 0) setNotice(`Not loaded — ${failed.join('; ')}`);
        history.arrive(payload);
        setResponse(payload);
        return payload;
      } catch (cause) {
        if (requestId.current !== id) return null;
        if (cause instanceof NetworkConfirmationRequired) {
          askingChain.current = cause.chain;
          setPending(cause.chain === chainId ? cause.confirmation : { ...cause.confirmation, message: `${chainName(cause.chain) ?? cause.chain}: ${cause.confirmation.message}` });
        } else {
          setError(cause instanceof Error ? cause.message : String(cause));
          history.arrive(null);
          setResponse(null);
        }
        return null;
      } finally {
        if (requestId.current === id) setLoading(false);
        if (inFlight.current === controller) inFlight.current = null;
      }
    },
    [chainId, roots, ranges, activeRange, scope, dismissPanels],
  );

  const refreshCoverage = useCallback(async () => {
    const chainParam = chainId ?? undefined;
    try {
      const next = await fetchCoverage(chainParam);
      setCoverage(next);
      const from = next.lowest_block ?? Math.max((next.chain_head ?? INITIAL_SELECTION.to) - HEAD_WINDOW, 0);
      const to = next.highest_block ?? next.chain_head ?? INITIAL_SELECTION.to;
      try {
        setHistogram(await fetchHistogram({ chain: chainParam, from_block: from, to_block: to, buckets: 80 }));
      } catch {
        setHistogram(null);
      }
    } catch {
      setCoverage(null);
      setHistogram(null);
    } finally {
      setCoverageLoaded(true);
    }
  }, [chainId]);

  const stopFetching = useCallback(() => {
    requestId.current += 1;
    inFlight.current?.abort();
    inFlight.current = null;
    setLoading(false);
    setNotice('Fetch stopped. Blocks fetched so far stay indexed.');
    void refreshCoverage();
  }, [refreshCoverage]);

  useEffect(() => {
    if (chainsLoaded) void refreshCoverage();
  }, [chainsLoaded, refreshCoverage]);

  const changeChain = useCallback((next: number) => {
    const picked = chains.find((candidate) => candidate.chain_id === next);
    if (!picked || picked.chain_id === chainId) return;
    storeChain(picked.chain_id);
    setActiveChain(picked);
    requestId.current += 1;
    inFlight.current?.abort();
    snapped.current = false;
    setChainId(picked.chain_id);
    setRoots((current) => rehomeRoots(current, picked.chain_id));
    setResponse(null);
    setTaintLayer(null);
    setPending(null);
    setError(null);
    setLoading(false);
    setCoverage(null);
    setHistogram(null);
    setCoverageLoaded(false);
    setPrimed(false);
    setSelectedId(null);
    setSelectedIds(new Set());
    setSelectedLinkId(null);
    setRemovedNodeIds(new Set());
    setHiddenTxs(new Set());
    setGroups([]);
    setDimmed(new Set());
  }, [chainId, chains]);

  useEffect(() => {
    if (!coverageLoaded || snapped.current) return;
    snapped.current = true;
    const next = coverage ? storedSelection(coverage, coverage.limits.max_blocks ?? FALLBACK_LIMITS.maxBlocks) : null;
    if (next) {
      setRanges((current) => inherit(current, next));
      setActiveRange(next.length - 1);
    }
    setPrimed(true);
  }, [coverageLoaded, coverage]);

  useEffect(() => {
    setRanges((current) =>
      inherit(current, current.map((range) => {
        const next = clampRange(range, blockLimits);
        return sameRange(range, next) ? range : next;
      })),
    );
  }, [blockLimits]);

  useEffect(() => {
    if (!primed) return;
    quietLoad.current = true;
    void run();
    quietLoad.current = false;
    // Initial build waits until coverage has supplied the most useful range.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [primed]);

  const submitFromTopBar = useCallback(
    (addresses: string[]) => {
      const additions = addresses
        .filter((address, index) => addresses.indexOf(address) === index)
        .filter((address) => !roots.some((root) => root.address === address))
        .map((address) => ({ address, depth: 1 }));
      const nextRoots = additions.length > 0 ? [...roots, ...additions] : roots;
      if (nextRoots !== roots) setRoots(nextRoots);
      const growing = !!response;
      void run(false, nextRoots, 'roots').then((payload) => {
        if (payload && growing) setIncrementalLayoutVersion((version) => version + 1);
      });
    },
    [response, roots, run],
  );

  const screenerChain = chain?.screener ? chain : null;
  const finishImport = useCallback((payload: GraphResponse | null) => {
    const next = importFollowUp.current;
    importFollowUp.current = null;
    if (!payload || !next) return;
    setRanges(next.ranges);
    setActiveRange(Math.max(next.ranges.length - 1, 0));
    void run(false, next.roots, 'roots', next.ranges).then((full) => {
      if (!full) return;
      setIncrementalLayoutVersion((version) => version + 1);
      setNotice(next.notice);
    });
  }, [run]);

  const importFromScreener = useCallback(
    ({ addresses, spans, points, order, keepRanges }: ImportPlan) => {
      const fresh = addresses.filter((address) => !roots.some((root) => root.address === address));
      if (roots.length + fresh.length > limits.maxRoots) {
        setNotice(`At most ${limits.maxRoots} investigation roots are allowed; this import would make ${roots.length + fresh.length}.`);
        return;
      }
      const base = keepRanges ? ranges : [];
      const fullRanges = mergeSpans([...base, ...spans]);
      const pointRanges = mergeSpans([...base, ...points]);
      const firstRanges = order === 'all' ? fullRanges : pointRanges;
      const nextRoots = [...roots, ...fresh.map((address) => ({ address, depth: 1 }))];
      const wallets = `${addresses.length} wallet${addresses.length === 1 ? '' : 's'}`;
      const done = order === 'contacts-only'
        ? `Added ${wallets} over ${points.length} contact block${points.length === 1 ? '' : 's'}.`
        : `Added ${wallets} over ${spans.length} range${spans.length === 1 ? '' : 's'}.`;
      setRanges(firstRanges);
      setActiveRange(Math.max(firstRanges.length - 1, 0));
      setRoots(nextRoots);
      const growing = !!response;
      const request = run(false, nextRoots, 'roots', firstRanges);
      if (order === 'contacts-first') importFollowUp.current = { roots: nextRoots, ranges: fullRanges, notice: done };
      void request.then((payload) => {
        if (!payload) return;
        if (growing) setIncrementalLayoutVersion((version) => version + 1);
        setSelectedId(addresses[0] ?? null);
        if (order === 'contacts-first') {
          setNotice(`Contact blocks loaded for ${wallets}; loading the rest of the ranges…`);
          finishImport(payload);
        } else {
          setNotice(done);
        }
      });
    },
    [finishImport, limits.maxRoots, ranges, response, roots, run],
  );

  const sweepBlocks = useCallback(() => {
    void run(false, roots, 'blocks');
  }, [roots, run]);

  const runTrace = useCallback(async (seeds: string[], settings: TraceSettings, confirmed = false) => {
    if (seeds.length === 0 || tracing) return;
    if (!confirmed) tracedChains.current.clear();
    waitingTrace.current = null;
    setPending(null);
    setTraceSettings(settings);
    writeTrace(settings);
    setTracing(true);
    try {
      const layers = await fetchCanvasTraces({
        ...settings,
        hops: Math.min(settings.hops, limits.maxDepth),
        chain: chainId ?? undefined,
        seeds,
        from_block: Math.min(selection.from, selection.to),
        to_block: Math.max(selection.from, selection.to),
        ranges: ranges.map((range) => ({
          from_block: Math.min(range.from, range.to),
          to_block: Math.max(range.from, range.to),
          source: range.source ?? 'auto',
          exact: range.exact ?? false,
        })),
      }, tracedChains.current);
      setTraceSeeds(null);
      setResponse((current) => (current ? withoutTaint(current) : current));
      setTaintLayer((current) => layers.reduce<GraphResponse | null>(mergeTraces, current));
      setShowTaint(true);
      if (layers.some((layer) => layer.taint?.risk)) openPanel('risk');
      setIncrementalLayoutVersion((version) => version + 1);
      const flows = layers.reduce((sum, layer) => sum + (layer.taint?.flows.length ?? 0), 0);
      const origins = layers.reduce((sum, layer) => sum + (layer.taint?.origins?.length ?? 0), 0);
      setNotice(flows === 0 && origins === 0
        ? 'The trace found no tainted movement in this block range.'
        : `Trace layer: ${flows} tainted transfers${origins > 0 ? `, ${origins} sources` : ''}.`);
    } catch (cause) {
      setTraceSeeds(null);
      if (cause instanceof NetworkConfirmationRequired) {
        waitingTrace.current = { seeds, settings };
        askingChain.current = cause.chain;
        setPending({ ...cause.confirmation, message: `${chainName(cause.chain) ?? cause.chain}: ${cause.confirmation.message}` });
      } else {
        setNotice(`Trace failed: ${cause instanceof Error ? cause.message : String(cause)}`);
      }
    } finally {
      setTracing(false);
    }
  }, [chainId, limits.maxDepth, openPanel, ranges, selection, tracing]);

  const scanInterplay = useCallback((members: string[]) => {
    const wanted = members.slice(0, limits.maxRoots);
    return fetchInterplayScan({
      chain: chainId ?? undefined,
      roots: wanted.map((address) => ({ address, depth: Math.min(SCAN_DEPTH, limits.maxDepth) })),
      from_block: Math.min(selection.from, selection.to),
      to_block: Math.max(selection.from, selection.to),
      ranges: ranges.map((range) => ({
        from_block: Math.min(range.from, range.to),
        to_block: Math.max(range.from, range.to),
        source: range.source ?? 'auto',
        exact: range.exact ?? false,
      })),
    }).then((scan) => ({ scan, left: members.length - wanted.length }));
  }, [chainId, limits.maxDepth, limits.maxRoots, ranges, selection]);

  const clearTaint = useCallback(() => {
    setTaintLayer(null);
    setResponse((current) => (current ? withoutTaint(current) : current));
  }, []);
  const hasTaint = !!taintLayer || !!response?.taint;

  const removeRoot = useCallback((address: string) => {
    setRoots((current) => current.filter((root) => root.address !== address));
  }, []);
  const changeDepth = useCallback((address: string, depth: number) => {
    setRoots((current) =>
      current.map((root) => (root.address === address ? { ...root, depth } : root)),
    );
  }, []);

  const buildFromHere = useCallback(
    async (nodeId: string) => {
      if (loading || buildingFrom.current) return;
      const known = roots.find((root) => root.address === nodeId);
      if (known && known.depth >= limits.maxDepth) {
        setBuildFeedback({ nodeId, kind: 'info', message: 'This root is already at the largest depth.' });
        return;
      }
      if (!known && roots.length >= limits.maxRoots) {
        setBuildFeedback({
          nodeId,
          kind: 'error',
          message: `At most ${limits.maxRoots} investigation roots are allowed.`,
        });
        return;
      }

      const nextRoots = known
        ? roots.map((root) => (root === known ? { ...root, depth: root.depth + 1 } : root))
        : [...roots, { address: nodeId, depth: 1 }];
      buildingFrom.current = true;
      setBuildingFromId(nodeId);
      setRoots(nextRoots);
      const payload = await run(false, nextRoots);
      buildingFrom.current = false;
      setBuildingFromId(null);
      if (payload) {
        setSelectedId(nodeId);
        setIncrementalLayoutVersion((version) => version + 1);
        setBuildFeedback({ nodeId, kind: 'success', message: 'Added as an investigation root.' });
      }
    },
    [limits.maxRoots, loading, roots, run],
  );

  const scanFromSelected = useCallback(async () => {
    if (loading || buildingFrom.current) return;
    const fresh = [...selectedIds].filter((id) => (isAddressNode(id) || isRemotePlace(id)) && !roots.some((root) => root.address === id));
    if (fresh.length === 0) {
      setNotice('Every selected address is already an investigation root.');
      return;
    }
    const room = limits.maxRoots - roots.length;
    if (room <= 0) {
      setNotice(`At most ${limits.maxRoots} investigation roots are allowed.`);
      return;
    }
    const added = fresh.slice(0, room);
    const nextRoots = [...roots, ...added.map((address) => ({ address, depth: 1 }))];
    buildingFrom.current = true;
    setBuildingFromId(added[0]);
    setRoots(nextRoots);
    const payload = await run(false, nextRoots);
    buildingFrom.current = false;
    setBuildingFromId(null);
    if (payload) {
      setIncrementalLayoutVersion((version) => version + 1);
      setNotice(
        added.length < fresh.length
          ? `Scanned from ${added.length} of ${fresh.length} selected addresses; the root limit is ${limits.maxRoots}.`
          : `Scanned from ${added.length} selected address${added.length === 1 ? '' : 'es'}.`,
      );
    }
  }, [limits.maxRoots, loading, roots, run, selectedIds]);

  const selectMany = useCallback((ids: Set<string>, mode: SelectMode = 'replace') => {
    dismissPanels();
    dockStore.dispatch({ type: 'activate', id: 'inspector' });
    if (mode === 'replace' || mode === 'neighborhood' || mode === 'leaves') setSelectedLinkId(null);
    setSelectedIds((current) => {
      const next = applySelection(current, ids, mode, modelRef.current);
      setSelectedId(next.size === 1 ? [...next][0] : null);
      return next;
    });
  }, [dismissPanels]);

  const networks = useMemo(() => networksOf(model, chainId ?? 1), [chainId, chains, model]);
  const showNetworks = useCallback((on: boolean) => {
    setAllNetworks(on);
    if (on) setFrozen(false);
  }, []);
  const addressIds = useMemo(() => new Set(addressModel.nodes.map((node) => node.id)), [addressModel]);
  const seedsOf = useCallback((ids: string[]) => {
    const seeds = new Set<string>();
    for (const id of ids) {
      const entity = entityIdOf(id);
      if (entity) for (const member of entityMembers.get(entity) ?? []) seeds.add(member);
      else if (isAddressNode(id) || isRemotePlace(id)) seeds.add(id);
    }
    return [...seeds];
  }, [entityMembers]);
  const highlightAddresses = useCallback((ids: string[]) => {
    const targets = new Set<string>();
    for (const id of ids) {
      const owner = collapsed ? graphEntities.owner.get(id) : undefined;
      const target = owner ? entityNodeId(owner.id) : id;
      if (model.byId.has(target)) targets.add(target);
    }
    if (targets.size === 0) {
      setNotice('None of these addresses is on the canvas.');
      return;
    }
    selectMany(targets);
    if (targets.size === 1) graph.current?.centerOn([...targets][0]);
  }, [displayMode, graphEntities.owner, model, selectMany]);

  const highlightTargets = useCallback((ids: string[]) => {
    const targets = new Set<string>();
    for (const id of ids) {
      const owner = collapsed ? graphEntities.owner.get(id) : undefined;
      const target = owner ? entityNodeId(owner.id) : id;
      if (model.byId.has(target)) targets.add(target);
    }
    return targets;
  }, [displayMode, graphEntities.owner, model]);
  const isHighlighted = useCallback((ids: string[]) => {
    const targets = highlightTargets(ids);
    return targets.size > 0 && [...targets].every((id) => selectedIds.has(id));
  }, [highlightTargets, selectedIds]);
  const unhighlightAddresses = useCallback((ids: string[]) => {
    const targets = highlightTargets(ids);
    setSelectedIds((current) => {
      const next = new Set(current);
      for (const id of targets) next.delete(id);
      return next;
    });
  }, [highlightTargets]);

  const valueAddresses = useCallback((field: string, value: string) => {
    const needle = value.trim().toLowerCase();
    if (!needle) return [];
    const out = new Set<string>();
    for (const graph of graphEntities.data?.entities ?? []) {
      if (!graph.facts.some((fact) => !fact.redacted && fact.field === field && (fact.value ?? '').trim().toLowerCase() === needle)) continue;
      for (const member of graph.members) out.add(parseAddressInput(member.address) ?? member.address.toLowerCase());
    }
    return [...out];
  }, [graphEntities.data]);
  const selectedEntities = useMemo(() => {
    const seen = new Map<string, { id: string; name: string }>();
    for (const id of selectedIds) {
      const entityId = entityIdOf(id);
      const owner = entityId ? graphEntities.byId.get(entityId)?.entity : graphEntities.owner.get(id);
      if (owner && !seen.has(owner.id)) seen.set(owner.id, { id: owner.id, name: owner.name });
    }
    return [...seen.values()];
  }, [graphEntities.byId, graphEntities.owner, selectedIds]);

  const select = useCallback((id: string | null, mode: SelectMode = 'replace') => {
    if (id === null) {
      dismissPanels();
      dockStore.dispatch({ type: 'collapse', ids: ['monitor', 'transactions', 'inspector'] });
      setSelectedLinkId(null);
      setSelectedId(null);
      setSelectedIds(new Set());
      setInspectorKept(true);
      return;
    }
    selectMany(new Set([id]), mode);
  }, [dismissPanels, selectMany]);

  const reshapeSelection = useCallback((reshape: (model: GraphModel, selected: Set<string>) => Set<string>) => {
    setSelectedIds((current) => {
      const next = reshape(modelRef.current, current);
      setSelectedId(next.size === 1 ? [...next][0] : null);
      return next;
    });
    setSelectedLinkId(null);
  }, []);

  const selectLink = useCallback((id: string | null, mode: SelectMode = 'replace') => {
    if (id === null) {
      select(null);
      return;
    }
    if (mode !== 'replace') {
      setSelectedLinkIds((current) => {
        const next = new Set(current);
        if (mode === 'remove') next.delete(id);
        else if (mode === 'toggle' && next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      });
      dockStore.dispatch({ type: 'activate', id: 'inspector' });
      return;
    }
    dismissPanels();
    setSelectedIds(new Set());
    setSelectedId(null);
    setSelectedLinkId(id);
    dockStore.dispatch({ type: 'activate', id: 'inspector' });
  }, [dismissPanels, select]);

  const toggleMark = useCallback(() => {
    const nodeIds = [...selectedIds].filter((id) => model.byId.has(id));
    const linkIds = [...selectedLinkIds];
    if (nodeIds.length === 0 && linkIds.length === 0) return;
    const unmark = nodeIds.every((id) => marked.nodes.has(id)) && linkIds.every((id) => marked.links.has(id));
    const nodes = new Set(marked.nodes);
    const links = new Set(marked.links);
    for (const id of nodeIds) {
      if (unmark) nodes.delete(id);
      else nodes.add(id);
    }
    for (const id of linkIds) {
      if (unmark) links.delete(id);
      else links.add(id);
    }
    setMarked({ nodes, links });
    setSelectedIds(new Set());
    setSelectedId(null);
    setSelectedLinkIds(new Set());
  }, [marked, model, selectedIds, selectedLinkIds]);

  const removeSelected = useCallback(() => {
    if (selectedIds.size === 0) return;
    setIncrementalLayoutVersion((version) => version + 1);
    setRemovedNodeIds((current) => new Set([...current, ...selectedIds]));
    setSelectedIds(new Set());
    setSelectedId(null);
  }, [selectedIds]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target?.isContentEditable;
      if (event.key === 'Escape') {
        if (event.defaultPrevented) return;
        if (shortcutsOpen) setShortcutsOpen(false);
        else if (tasksOpen && !pinned.includes('tasks')) setTasksOpen(false);
        else if (labelTableOpen && !pinned.includes('labeltable')) setLabelTableOpen(false);
        else if (viewPanels.some((kind) => !pinned.includes(VIEW_PANEL_ID[kind]))) setViewPanels((current) => current.filter((kind) => pinned.includes(VIEW_PANEL_ID[kind])));
        else if (relationFocus && !pinned.includes('relation')) setRelationFocus(null);
        else if (rawFocus && !pinned.includes('rawtx')) setRawFocus(null);
        else if (rawGraphOpen && rawDetails && !pinned.includes('rawnode')) setRawDetails(false);
        else if (rawGraphOpen && !pinned.includes('rawgraph')) setRawGraphOpen(false);
        else if (monitorOpen && !pinned.includes('monitor')) setMonitorOpen(false);
        else if ((selectedIds.size > 0 || selectedId || selectedLinkId) && !pinned.includes('inspector')) {
          setSelectedIds(new Set());
          setSelectedId(null);
          setSelectedLinkId(null);
        } else if (inspectorKept && !pinned.includes('inspector')) setInspectorKept(false);
        else if (openPanels.some((panel) => !pinned.includes(panel))) closeUnpinnedPanels();
        else if (sheetOpen && !pinned.includes('transactions')) setSheetOpen(false);
        else if (pending) setPending(null);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.code === 'KeyP') {
        event.preventDefault();
        setPaletteOpen((open) => !open);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.code === 'KeyF') {
        event.preventDefault();
        setCanvasSearchOpen(true);
        return;
      }
      if ((event.key === 'Delete' || event.key === 'Backspace') && selectedIds.size > 0 && !typing) {
        event.preventDefault();
        removeSelected();
        return;
      }
      if (typing) return;
      if ((event.ctrlKey || event.metaKey) && event.code === 'KeyA') {
        event.preventDefault();
        reshapeSelection((model) => new Set(model.nodes.map((node) => node.id)));
        return;
      }
      if (!event.ctrlKey && !event.metaKey && !event.altKey) {
        const reshape = event.code === 'KeyE' && !event.shiftKey
          ? grow
          : event.code === 'KeyQ' && !event.shiftKey
          ? shrink
          : event.code === 'KeyN' && !event.shiftKey
            ? neighborsOnly
            : event.code === 'KeyC' && !event.shiftKey
              ? component
              : event.code === 'KeyI' && !event.shiftKey
                ? invert
                : null;
        if (reshape) {
          event.preventDefault();
          reshapeSelection(reshape);
          return;
        }
        if (event.key === '?') {
          event.preventDefault();
          setShortcutsOpen((open) => !open);
          return;
        }
      }
      const annotationShortcut: Record<string, AnnotationTool> = { v: 'select', t: 'text', a: 'arrow', r: 'rectangle', o: 'ellipse', p: 'pencil', d: 'diamond' };
      const plain = !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey;
      const tool = plain ? annotationShortcut[event.key.toLowerCase()] : undefined;
      if (tool) {
        setAnnotationTool(tool);
        return;
      }
      if (event.key === '/') {
        event.preventDefault();
        openPanel('filters');
        window.requestAnimationFrame(() => document.getElementById('f-search')?.focus());
      } else if (event.key === 'f' && plain) {
        graph.current?.fit();
      } else if (event.key === ' ' && plain) {
        event.preventDefault();
        setFrozen((value) => !value);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [closeUnpinnedPanels, inspectorKept, monitorOpen, openPanel, openPanels, pending, pinned, removeSelected, reshapeSelection, selectedId, selectedIds.size, selectedLinkId, sheetOpen, shortcutsOpen, tasksOpen, labelTableOpen, rawGraphOpen, rawFocus, rawDetails, relationFocus, viewPanels]);

  const settled = useRef({ raw: rawModel, shown: model, entities: entitiesNodes.current });
  const layoutNow = (): LayoutSnapshot => ({
    nodes: placesOf(settled.current.shown.byId, placesOf(settled.current.raw.byId)),
    entities: placesOf(settled.current.entities),
  });
  useLayoutEffect(() => {
    history.observe({
      chainId,
      scope,
      roots,
      ranges,
      activeRange,
      filters: filterState,
      removed: removedNodeIds,
      hiddenTxs,
      hiddenEntities: hiddenEntityIds,
      groups,
      marked,
      dimmed,
      focus,
      path: stops,
      kept: entityView.kept,
      annotations,
      response,
      trace: taintLayer,
    }, loadRun, layoutNow, Date.now());
    settled.current = { raw: rawModel, shown: model, entities: entitiesNodes.current };
  });

  const travelled = useRef(false);
  const applySnapshot = (target: CanvasSnapshot, layout: LayoutSnapshot | null, abort: boolean) => {
    if (abort) {
      requestId.current += 1;
      inFlight.current?.abort();
      inFlight.current = null;
      importFollowUp.current = null;
      setLoading(false);
      setPending(null);
      setBuildFeedback(null);
    }
    setError(null);
    setScope(target.scope);
    setRoots(target.roots);
    setRanges(target.ranges);
    setActiveRange(target.activeRange);
    restoredFilters.current = target.filters;
    setFilterState(target.filters);
    setRemovedNodeIds(target.removed);
    setHiddenTxs(target.hiddenTxs);
    setHiddenEntityIds(target.hiddenEntities);
    setGroups(target.groups);
    setMarked(target.marked);
    setDimmed(target.dimmed);
    if (target.focus !== focus) changeFocus(target.focus);
    setStops(target.path);
    if (target.kept !== entityView.kept) entityView.setKept(target.kept);
    setAnnotations(target.annotations);
    setResponse(target.response);
    setTaintLayer(target.trace);
    if (!layout) return;
    restored.current = layout.nodes;
    travelled.current = true;
    savedEntities.current = new Map([
      ...savedEntities.current,
      ...[...layout.entities].map(([id, { x, y, fx }]) => [id, { x, y, pinned: fx !== null && fx !== undefined }] as const),
    ]);
    setIncrementalLayoutVersion((version) => version + 1);
    setRestoredLayoutVersion((version) => version + 1);
  };
  const placeNodes = (canvas: CanvasKind, places: Map<string, NodePlace>) => {
    const handle = canvasHandles[canvas].current;
    if (handle) {
      handle.place(places);
      return;
    }
    const nodes = canvas === 'entities' ? entitiesNodes.current : canvas === 'timeline' ? timelineNodes.current : modelRef.current.byId;
    for (const [id, place] of places) {
      const node = nodes.get(id);
      if (node) Object.assign(node, place, { vx: 0, vy: 0 });
    }
  };
  const travel = (step: Travel<CanvasKind> | null, empty: string) => {
    if (!step) setNotice(empty);
    else if (step.kind === 'move') for (const { canvas: kind, places } of step.moves) placeNodes(kind, places);
    else applySnapshot(step.target, step.layout, step.abort);
  };
  const undo = () => travel(history.undo(layoutNow), 'Nothing to undo.');
  const redo = () => travel(history.redo(layoutNow), 'Nothing to redo.');
  const travelRef = useRef({ undo, redo });
  travelRef.current = { undo, redo };
  useEffect(() => {
    if (!travelled.current) return;
    travelled.current = false;
    restored.current = null;
  }, [restoredLayoutVersion]);

  const canvasState = useCallback((): CanvasState => ({
    chainId: chainId ?? defaultChain ?? 1,
    allNetworks,
    scope,
    roots,
    selection,
    ranges,
    filters: filterState,
    labelMode: views.graph.labelMode,
    showFlow: views.graph.showFlow,
    removed: removedNodeIds,
    hiddenTxs,
    groups,
    dimmed,
    path: stops,
    annotations,
    positions: positionsOf(modelRef.current),
    graph: response,
    trace: taintLayer,
  }), [allNetworks, annotations, chainId, defaultChain, dimmed, filterState, groups, hiddenTxs, views.graph.labelMode, ranges, removedNodeIds, response, taintLayer, roots, scope, selection, stops, views.graph.showFlow]);

  const currentPrint = useMemo(() => fingerprint(canvasState()), [canvasState]);
  const saveState: SaveState = saving ? 'saving' : saveError ? 'error' : canvas && savedPrint === currentPrint ? 'clean' : 'dirty';

  const documentForSave = useCallback((): { document: CanvasDocument; trimmed: boolean } => {
    const state = canvasState();
    const shared = {
      ...state,
      graph: state.graph ? withoutUserLabels(state.graph) : null,
      trace: state.trace ? withoutUserLabels(state.trace) : null,
    };
    const full = toDocument(shared, true);
    if (documentBytes(full) <= SNAPSHOT_BUDGET) return { document: full, trimmed: false };
    const lean = toDocument(shared, false);
    if (documentBytes(lean) <= SNAPSHOT_BUDGET) return { document: lean, trimmed: true };
    return { document: { ...lean, trace: null }, trimmed: true };
  }, [canvasState]);

  const applyDocument = useCallback((document: CanvasDocument) => {
    const picked = chains.find((candidate) => candidate.chain_id === document.chain_id);
    if (!picked) {
      setNotice(`Chain ${document.chain_id} is not served here — opening the saved graph read-only; scans and RPC stay off until the server serves that chain.`);
    }

    requestId.current += 1;
    snapped.current = true;
    if (picked && picked.chain_id !== chainId) {
      storeChain(picked.chain_id);
      setActiveChain(picked);
      setChainId(picked.chain_id);
      setCoverage(null);
      setHistogram(null);
      setCoverageLoaded(false);
    }
    setPending(null);
    setError(null);
    setLoading(false);
    setSelectedId(null);
    setSelectedIds(new Set());
    setSelectedLinkId(null);
    setScope(document.scope === 'blocks' ? 'blocks' : 'roots');
    setTaintLayer(document.trace);
    setTraceSeeds(null);
    const across = document.all_networks ?? document.roots.some((root) => isRemotePlace(root.address));
    setAllNetworks(across);
    setRoots(document.roots);
    setRanges(document.ranges);
    setActiveRange(Math.max(document.ranges.findIndex((range) => range.from === document.selection.from && range.to === document.selection.to), 0));
    setFilterState(document.filters);
    setViews((current) => ({ ...current, graph: { ...current.graph, labelMode: document.label_mode, showFlow: document.show_flow } }));
    setRemovedNodeIds(new Set(document.removed));
    setHiddenTxs(new Set(document.hidden_txs));
    setGroups(document.groups);
    setDimmed(new Set(document.dimmed));
    setStops(document.path);
    history.rebase(document.groups);
    setAnnotations(document.annotations);

    const positions = restoredPositions(document);
    modelRef.current = EMPTY_MODEL;
    restored.current = positions.size > 0 ? positions : null;
    if (document.graph) {
      setResponse(document.graph);
      setFrozen(positions.size > 0);
      if (positions.size > 0) setRestoredLayoutVersion((version) => version + 1);
    } else {
      setResponse(null);
      runAfterLoad.current = true;
    }

    return fingerprint({
      chainId: document.chain_id,
      allNetworks: across,
      scope: document.scope,
      roots: document.roots,
      selection: document.selection,
      ranges: document.ranges,
      filters: document.filters,
      labelMode: document.label_mode,
      showFlow: document.show_flow,
      removed: new Set(document.removed),
      hiddenTxs: new Set(document.hidden_txs),
      groups: document.groups,
      dimmed: new Set(document.dimmed),
      path: document.path,
      annotations: document.annotations,
      positions,
      graph: document.graph,
      trace: document.trace,
    });
  }, [chainId, chains]);

  useEffect(() => {
    if (!runAfterLoad.current) return;
    runAfterLoad.current = false;
    quietLoad.current = true;
    void run();
    quietLoad.current = false;
  }, [run]);

  const refreshUserLabels = useCallback(async (addresses: string[], chain: number | null = chainId) => {
    if (!account.me || chain === null || addresses.length === 0) return;
    const fresh = new Map<string, UserLabel[]>(addresses.map((address) => [address.toLowerCase(), []]));
    for (let start = 0; start < addresses.length; start += LABEL_CHUNK) {
      const chunk = addresses.slice(start, start + LABEL_CHUNK);
      for (const label of await labelApi.list(chain, chunk)) {
        fresh.get(label.address.toLowerCase())?.push(label);
      }
    }
    updateGraphs((graph) => withUserLabels(graph, fresh));
    await reloadLabelMarks();
  }, [account.me, chainId, updateGraphs]);

  const userId = account.me?.user.id;
  useEffect(() => {
    clearLabelMarks();
    if (userId) void reloadLabelMarks().catch(() => undefined);
  }, [userId]);

  const viewedVersion = useRef<{ canvas: string; at: string } | null>(null);
  const layoutScope = (id: string) => (viewedVersion.current?.canvas === id ? `${id}@${viewedVersion.current.at}` : id);
  useLayoutWriter(() => {
    if (publicView) return [];
    const scope = canvas ? layoutScope(canvas.id) : 'local';
    return [{ scope, nodes: modelRef.current.byId }, { scope: `${scope}|entities`, nodes: entitiesNodes.current }];
  });
  const adoptLayout = useCallback((scope: string, document: CanvasDocument, since: number) => {
    const graphLayout = readLayout(scope);
    if (graphLayout && graphLayout.at > since) Object.assign(document.positions, Object.fromEntries(graphLayout.positions));
    const entityLayout = readLayout(`${scope}|entities`);
    savedEntities.current = entityLayout && entityLayout.at > since ? entityLayout.positions : new Map();
    entitiesNodes.current = new Map();
    entitiesDragged.current.clear();
  }, []);

  const openCanvas = useCallback(async (id: string, at?: string): Promise<boolean> => {
    const before = currentCanvasContext();
    try {
      const opened = await canvasApi.open(id, at);
      setCanvasContext(opened.canvas.id, canEditCanvas(opened.canvas), opened.canvas.case_id);
      const document = parseDocument(opened.document);
      viewedVersion.current = at ? { canvas: opened.canvas.id, at } : null;
      adoptLayout(at ? `${opened.canvas.id}@${at}` : opened.canvas.id, document, Date.parse(opened.opened?.created_at ?? opened.canvas.updated_at));
      const print = applyDocument(document);
      const saved = [...document.graph?.nodes ?? [], ...document.trace?.nodes ?? []];
      void refreshUserLabels([...new Set(saved.map((node) => node.address).filter(isAddressNode))], document.chain_id).catch(() => undefined);
      const fromAutosave = opened.opened?.kind === 'autosave';
      setCanvas(opened.canvas);
      setOpenedVersion(opened.opened);
      setSavedPrint(fromAutosave ? null : print);
      autosavedPrint.current = print;
      setLastAutosave(fromAutosave ? opened.opened?.created_at ?? null : null);
      setAutosaveFailed(false);
      setSaveError(null);
      setPublicView(false);
      setDialog(null);
      setUrlParam('canvas', opened.canvas.id);
      if (account.me) writeLastCanvas(account.me.user.id, opened.canvas.id);
      return true;
    } catch (cause) {
      setCanvasContext(before?.id ?? null, before?.writable, before?.caseId, before?.caseWritable);
      setNotice(`Could not open the canvas: ${errorText(cause)}`);
      return false;
    }
  }, [account.me, adoptLayout, applyDocument, refreshUserLabels]);

  const save = useCallback(async (label?: string) => {
    if (publicView) return;
    if (!account.me) {
      setDialog('auth');
      return;
    }
    if (!canvas || !canEditCanvas(canvas)) {
      setSaveError(null);
      setDialog('save');
      return;
    }

    const { document, trimmed } = documentForSave();
    const print = currentPrint;
    setSaving(true);
    setSaveError(null);
    try {
      let saved: CanvasInfo;
      try {
        saved = await canvasApi.update(canvas.id, canvas.version, { document, chain_id: document.chain_id, snapshot_label: label });
      } catch (cause) {
        if (!(cause instanceof ApiError) || cause.status !== 409) throw cause;
        if (!window.confirm(`${cause.message}\n\nOverwrite it with your version?`)) throw cause;
        const latest = await canvasApi.open(canvas.id, 'snapshot');
        saved = await canvasApi.update(canvas.id, latest.canvas.version, { document, chain_id: document.chain_id, snapshot_label: label });
      }
      viewedVersion.current = null;
      setCanvas(saved);
      setSavedPrint(print);
      setOpenedVersion(null);
      autosavedPrint.current = print;
      setDialog((current) => (current === 'snapshot' ? null : current));
      if (trimmed) setNotice('The graph is too big to store whole: the canvas keeps roots, range, layout and drawings, and rebuilds the graph on open.');
    } catch (cause) {
      setSaveError(errorText(cause));
      setNotice(`Not saved: ${errorText(cause)}`);
    } finally {
      setSaving(false);
    }
  }, [account.me, canvas, currentPrint, documentForSave, publicView]);

  const saveNew = useCallback(async (title: string, owner: OwnerRequest) => {
    const { document, trimmed } = documentForSave();
    const print = currentPrint;
    setSaving(true);
    setSaveError(null);
    try {
      const created = await canvasApi.create(title, document.chain_id, owner, document);
      setCanvas(created);
      setSavedPrint(print);
      setOpenedVersion(null);
      setLastAutosave(null);
      autosavedPrint.current = print;
      setDialog(null);
      setUrlParam('canvas', created.id);
      if (account.me) writeLastCanvas(account.me.user.id, created.id);
      if (trimmed) setNotice('The graph is too big to store whole: the canvas keeps roots, range, layout and drawings, and rebuilds the graph on open.');
    } catch (cause) {
      setSaveError(errorText(cause));
    } finally {
      setSaving(false);
    }
  }, [account.me, currentPrint, documentForSave]);

  const detachCanvas = useCallback(() => {
    setCanvas(null);
    setSavedPrint(null);
    setOpenedVersion(null);
    setLastAutosave(null);
    setSaveError(null);
    setPublicView(false);
    setUrlParam('canvas', null);
    if (account.me) writeLastCanvas(account.me.user.id, null);
  }, [account.me]);

  const newEmptyCanvas = useCallback(() => {
    requestId.current += 1;
    inFlight.current?.abort();
    detachCanvas();
    clearSession();
    clearLayout('local');
    clearLayout('local|entities');
    savedEntities.current = new Map();
    setLoading(false);
    setPending(null);
    setError(null);
    setResponse(null);
    setTaintLayer(null);
    setTraceSeeds(null);
    setRoots([]);
    setScope('roots');
    setRanges([INITIAL_SELECTION]);
    setActiveRange(0);
    setFilterState(DEFAULT_FILTERS);
    setSearch('');
    setSelectedId(null);
    setSelectedIds(new Set());
    setSelectedLinkId(null);
    setRemovedNodeIds(new Set());
    setHiddenTxs(new Set());
    const noGroups: GraphGroup[] = [];
    setGroups(noGroups);
    history.rebase(noGroups);
    setDimmed(new Set());
    setStops([]);
    setAnnotations([]);
    modelRef.current = EMPTY_MODEL;
    restored.current = null;
    runAfterLoad.current = false;
    setFrozen(false);
    setSavedPrint(null);
    autosavedPrint.current = null;
    setDialog(null);
  }, [detachCanvas]);

  const restoreLocalSession = useCallback(() => {
    const raw = readSession();
    if (!raw) return;
    try {
      const document = parseDocument(raw);
      adoptLayout('local', document, 0);
      applyDocument(document);
    } catch {
      return;
    }
  }, [adoptLayout, applyDocument]);

  const restoreSession = useCallback(async (me: Me): Promise<boolean> => {
    const last = readLastCanvas(me.user.id);
    if (!last) return false;
    if (await openCanvas(last)) return true;
    writeLastCanvas(me.user.id, null);
    return false;
  }, [openCanvas]);

  const signedIn = useCallback((me: Me) => {
    account.setMe(me);
    setDialog(null);
    if (!canvas) void restoreSession(me);
    const shown = [...response?.nodes ?? [], ...taintLayer?.nodes ?? []];
    void refreshUserLabels([...new Set(shown.map((node) => node.address))]).catch(() => undefined);
  }, [account, canvas, refreshUserLabels, response, restoreSession, taintLayer]);

  useEffect(() => {
    if (sessionRestored.current || !chainsLoaded || !account.ready) return;
    sessionRestored.current = true;
    if (urlParam('share') || urlParam('canvas')) return;
    if (account.me) {
      void restoreSession(account.me).then((opened) => {
        if (!opened) restoreLocalSession();
      });
      return;
    }
    restoreLocalSession();
    if (account.config?.enabled) setDialog('auth');
  }, [account.config?.enabled, account.me, account.ready, chainsLoaded, restoreLocalSession, restoreSession]);

  useEffect(() => {
    if (canvas || publicView || (roots.length === 0 && !response)) return;
    const timer = window.setTimeout(() => writeSession(toDocument(canvasState(), false)), SESSION_WRITE_MS);
    return () => window.clearTimeout(timer);
  }, [canvas, canvasState, publicView, response, roots.length]);

  const autosave = useCallback(async () => {
    if (!canvas || !canEditCanvas(canvas) || publicView || saving) return;
    const print = currentPrint;
    if (print === savedPrint || print === autosavedPrint.current) return;
    try {
      const version = await canvasApi.autosave(canvas.id, documentForSave().document);
      autosavedPrint.current = print;
      setLastAutosave(version.created_at);
      setAutosaveFailed(false);
    } catch {
      setAutosaveFailed(true);
    }
  }, [canvas, currentPrint, documentForSave, publicView, savedPrint, saving]);
  const autosaveRef = useRef(autosave);
  autosaveRef.current = autosave;

  useEffect(() => {
    const timer = window.setInterval(() => void autosaveRef.current(), AUTOSAVE_MS);
    const onHide = () => {
      if (document.visibilityState === 'hidden') void autosaveRef.current();
    };
    document.addEventListener('visibilitychange', onHide);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onHide);
    };
  }, []);

  const leaveCanvas = async (): Promise<boolean> => {
    const unsaved = () => canvas !== null && savedPrint !== currentPrint && autosavedPrint.current !== currentPrint;
    if (unsaved()) await autosaveRef.current();
    return !unsaved() || window.confirm('Your canvas has changes that are not saved or autosaved yet. Open another one anyway?');
  };
  const openCaseCanvas = async (id: string, focus: string | null): Promise<boolean> => {
    if (id !== canvas?.id) {
      if (!(await leaveCanvas()) || !(await openCanvas(id))) return false;
    }
    if (focus) setCaseFocus({ canvas: id, target: focus.toLowerCase() });
    return true;
  };
  const handedOver = useCallback((changed: CanvasInfo) => {
    setCanvas((current) => (current?.id === changed.id ? { ...current, owner: changed.owner, access: changed.access, version: changed.version } : current));
  }, []);
  const placeCanvas = useCallback((id: string, caseId: string | null) => {
    setCanvas((current) => (current?.id === id ? { ...current, case_id: caseId } : current));
  }, []);
  useEffect(() => {
    if (!caseFocus || canvas?.id !== caseFocus.canvas) return;
    const { target } = caseFocus;
    const link = model.links.find((item) => item.txs.some((tx) => tx.tx_hash.toLowerCase() === target));
    if (model.byId.has(target)) {
      select(target);
      graph.current?.centerOn(target);
    } else if (link) {
      selectLink(link.id);
      graph.current?.centerOn(link.source.id);
    } else {
      setNotice('This is not on the canvas now: a filter may hide it, or it is not loaded.');
    }
    setCaseFocus(null);
  }, [canvas?.id, caseFocus, model, select, selectLink]);

  const signedOut = useCallback(() => {
    setCaseScreen(false);
    account.setMe(null);
    setDialog(null);
    detachCanvas();
    updateGraphs(withoutUserLabels);
  }, [account, detachCanvas, updateGraphs]);

  const accountAction = useCallback((action: AccountAction) => {
    if (action === 'logout') {
      void account.logout().finally(signedOut);
      return;
    }
    if (action === 'entities') {
      setEntityTarget(null);
      openPanel('registry');
      return;
    }
    if (action === 'claims' || action === 'case') {
      openPanel(action);
      return;
    }
    if (action === 'rpc') {
      openPanel('rpc');
      return;
    }
    if (action === 'label-sources') {
      openPanel('labelsrc');
      return;
    }
    setDialog(action);
  }, [account, openPanel, signedOut]);

  const exportJson = useCallback(() => {
    const data = graphExport({
      model: plainOf(plainShown()),
      chain,
      roots,
      selection,
      groups,
      hiddenNodes: removedNodeIds,
      hiddenTxs,
      allEdges: response?.edges ?? [],
    });
    const name = (canvas?.title ?? `ledgerscope-${chain?.slug ?? 'graph'}-${selection.from}-${selection.to}`)
      .replace(/[^\w.-]+/g, '-');
    downloadJson(data, `${name}.json`);
  }, [canvas?.title, chain, groups, hiddenTxs, plainOf, plainShown, removedNodeIds, response, roots, selection]);

  const paletteCommands = useMemo<Command[]>(() => {
    const list: Command[] = [
      { id: 'undo', group: 'Canvas', title: 'Undo', run: () => travelRef.current.undo() },
      { id: 'redo', group: 'Canvas', title: 'Redo', run: () => travelRef.current.redo() },
      { id: 'fit', group: 'View', title: 'Fit graph to screen', keys: 'f', run: () => graph.current?.fit() },
      { id: 'freeze', group: 'View', title: frozen ? 'Unfreeze layout' : 'Freeze layout', keys: 'space', run: () => setFrozen((value) => !value) },
      { id: 'theme', group: 'View', title: theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme', run: () => setTheme(theme === 'dark' ? 'light' : 'dark') },
      { id: 'monitor', group: 'View', title: monitorOpen ? 'Close RPC monitor' : 'Open RPC monitor', run: () => setMonitorOpen((value) => !value) },
      { id: 'tasks', group: 'View', title: tasksOpen ? 'Close background tasks' : 'Open background tasks', run: () => setTasksOpen((value) => !value) },
      { id: 'zoom-in', group: 'View', title: 'Zoom in', run: () => graph.current?.zoomBy(1.35) },
      { id: 'zoom-out', group: 'View', title: 'Zoom out', run: () => graph.current?.zoomBy(1 / 1.35) },
      { id: 'flow', group: 'View', title: showFlow ? 'Hide flow animation' : 'Show flow animation', run: () => setShowFlow((value) => !value) },
      { id: 'auto-labels', group: 'View', title: autoFetchLabels ? 'Stop fetching labels automatically' : 'Fetch labels automatically', run: () => setAutoFetchLabels((value) => !value) },
      { id: 'taint', group: 'View', title: showTaint ? 'Hide traces' : 'Show traces', run: () => setShowTaint((value) => !value) },
      { id: 'transfers', group: 'View', title: showTransfers ? 'Hide money flows' : 'Show money flows', run: () => setShowTransfers((value) => !value) },
      { id: 'entity-outlines', group: 'View', title: showEntityOutlines ? 'Hide entity outlines' : 'Outline entities on the canvas', run: () => setShowEntityOutlines((value) => !value) },
      { id: 'entity-links', group: 'View', title: showEntityLinks ? 'Hide entity data links' : 'Show entity data links', run: () => setShowEntityLinks((value) => !value) },
      { id: 'mode-addresses', group: 'View', title: 'Display: addresses', run: () => setDisplayMode('addresses') },
      { id: 'mode-entities', group: 'View', title: 'Display: one node per entity', run: () => setDisplayMode('entities') },
      { id: 'raw-graph', group: 'View', title: 'Raw graph', run: () => { setRawGraphOpen(true); dockStore.dispatch({ type: 'activate', id: 'rawgraph', reveal: true }); } },
      { id: 'graph-view', group: 'View', title: graphView ? 'Close the graph panel' : 'Open the graph panel', run: () => showCanvas('graph', !graphView) },
      { id: 'timeline', group: 'View', title: timeline ? 'Close the timeline panel' : 'Open the timeline panel', run: () => showCanvas('timeline', !timeline) },
      ...(entitiesAvailable ? [{ id: 'entities-view', group: 'View', title: entitiesView ? 'Close the entity view' : 'Open the entity view', run: () => showCanvas('entities', !entitiesView) }] : []),
      { id: 'sweep', group: 'Graph', title: 'Sweep all transactions in the block range', run: sweepBlocks },
      ...(screenerChain ? [{ id: 'screener', group: 'Graph', title: `Smart import: wallet activity from ${screenerChain.screener}`, run: () => openPanel('smartimport') }] : []),
      ...(hasTaint ? [{ id: 'taint-clear', group: 'Graph', title: 'Clear taint layer', run: clearTaint }] : []),
      { id: 'new-canvas', group: 'Canvas', title: 'New empty canvas', run: newEmptyCanvas },
      { id: 'unpin', group: 'Canvas', title: 'Unpin all nodes', run: () => graph.current?.unpinAll() },
      { id: 'report', group: 'Canvas', title: 'Report: PDF, HTML, Markdown', run: () => setReportMode('report') },
      { id: 'export-data', group: 'Canvas', title: 'Export data: CSV, JSON', run: () => setReportMode('data') },
      { id: 'export-png', group: 'Canvas', title: 'Export PNG', run: () => graph.current?.exportPng('ledgerscope.png') },
      { id: 'export-json', group: 'Canvas', title: 'Export JSON', run: exportJson },
      { id: 'search', group: 'Canvas', title: 'Search nodes on canvas', keys: 'Ctrl+F', run: () => setCanvasSearchOpen(true) },
      {
        id: 'filters',
        group: 'Canvas',
        title: 'Open filters',
        keys: '/',
        run: () => {
          openPanel('filters');
          window.requestAnimationFrame(() => document.getElementById('f-search')?.focus());
        },
      },
      { id: 'layout-reset', group: 'View', title: 'Reset panel layout', run: () => dockStore.dispatch({ type: 'reset' }) },
      { id: 'shortcuts', group: 'Help', title: 'Selection shortcuts', keys: '?', run: () => setShortcutsOpen(true) },
      { id: 'info', group: 'Help', title: 'About Ledgerscope', run: () => accountAction('info') },
      { id: 'rpc', group: 'Settings', title: 'RPC nodes', run: () => accountAction('rpc') },
      { id: 'raw-data', group: 'Settings', title: 'Load raw data', run: () => accountAction('info') },
      { id: 'tls', group: 'Settings', title: 'TLS deanonymization', run: () => accountAction('tls') },
    ];
    if (account.me) {
      list.push(
        { id: 'canvases', group: 'Account', title: 'Browse canvases', run: () => accountAction('canvases') },
        { id: 'case', group: 'Account', title: 'Case', run: () => accountAction('case') },
        { id: 'case-screen', group: 'Account', title: 'All cases and the case map', run: () => setCaseScreen(true) },
        { id: 'save', group: 'Account', title: 'Save canvas', run: () => setDialog('save') },
        { id: 'teams', group: 'Account', title: 'Teams', run: () => accountAction('teams') },
        { id: 'labels', group: 'Account', title: 'Labels', run: () => accountAction('labels') },
        { id: 'label-manager', group: 'Account', title: 'Label manager', run: () => { setLabelTableOpen(true); dockStore.dispatch({ type: 'activate', id: 'labeltable', reveal: true }); } },
        { id: 'label-sources', group: 'Account', title: 'Label sources and refetch', run: () => accountAction('label-sources') },
        { id: 'entities', group: 'Registry', title: 'Entities', run: () => accountAction('entities') },
        { id: 'entities-panel', group: 'Registry', title: 'Entities on the canvas', run: () => openPanel('entities') },
        { id: 'interplay-panel', group: 'Registry', title: 'Entity interplay analysis', run: () => openPanel('interplay') },
        { id: 'claims', group: 'Registry', title: 'Claims', run: () => accountAction('claims') },
        { id: 'registry', group: 'Registry', title: 'Registry settings', run: () => accountAction('registry') },
        { id: 'exchange', group: 'Registry', title: 'Import and export', run: () => setDialog('exchange') },
        { id: 'profile', group: 'Account', title: 'Profile', run: () => accountAction('profile') },
        { id: 'logout', group: 'Account', title: 'Sign out', run: () => accountAction('logout') },
      );
    } else if (account.config?.enabled) {
      list.push({ id: 'signin', group: 'Account', title: 'Sign in', run: () => setDialog('auth') });
    }
    const paletteHotkeys: Record<string, HotkeyId> = {
      undo: 'undo', redo: 'redo', theme: 'theme', monitor: 'monitor', 'zoom-in': 'zoom-in', 'zoom-out': 'zoom-out', flow: 'flow', unpin: 'unpin',
      'export-png': 'export-png', 'export-json': 'export-json', canvases: 'canvases', case: 'case', 'case-screen': 'case-screen', save: 'save', teams: 'teams',
      labels: 'labels-mine', entities: 'entities', claims: 'claims', registry: 'registry', rpc: 'rpc', tls: 'tls-deanon',
    };
    return list.map((command) => {
      const hotkey = paletteHotkeys[command.id];
      return hotkey && !command.keys ? { ...command, keys: hotkeyLabel(hotkey) } : command;
    });
  }, [account.me, account.config?.enabled, accountAction, clearTaint, exportJson, frozen, hasTaint, monitorOpen, newEmptyCanvas, openPanel, screenerChain, setTheme, showEntityLinks, showEntityOutlines, showFlow, showTaint, autoFetchLabels, showTransfers, showCanvas, sweepBlocks, theme, timeline, graphView, tasksOpen]);

  const openEntity = useCallback((id: string) => {
    setEntityTarget(id);
    openPanel('registry');
  }, [openPanel]);

  const focusRegistryAddress = useCallback((chain: number, raw: string) => {
    const id = parseAddressInput(raw);
    if (chain !== chainId) {
      setNotice('That address lives on another chain, switch the chain to see it.');
      return;
    }
    if (id && model.byId.has(id)) {
      setDialog(null);
      setSelectedId(id);
      graph.current?.centerOn(id);
    } else {
      setNotice('This address is not on the current graph.');
    }
  }, [chainId, model]);

  useEffect(() => {
    if (openedFromUrl.current || !chainsLoaded || !account.ready) return;
    const token = urlParam('share');
    const id = urlParam('canvas');
    if (!token && !id) return;
    openedFromUrl.current = true;
    if (token) {
      void canvasApi.openPublic(token)
        .then((opened) => {
          applyDocument(parseDocument(opened.document));
          setCanvas(null);
          setPublicView(true);
          setNotice(`Read-only copy of “${opened.title}”.`);
        })
        .catch((cause) => setNotice(`This shared link does not open: ${errorText(cause)}`));
    } else if (id && account.me) {
      void openCanvas(id);
    } else if (id) {
      setDialog('auth');
      openedFromUrl.current = false;
    }
  }, [account.me, account.ready, applyDocument, chainsLoaded, openCanvas]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 's') {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [save]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 6000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const activeScan = loading
    ? monitor.scans.find((job) => job.running && job.chain_id === chainId && job.started_ms >= loadStartedAt.current - 2000) ?? null
    : null;

  const activeBuild = loading && !activeScan
    ? monitor.builds.find((job) => job.running && job.chain_id === chainId && job.started_ms >= loadStartedAt.current - 2000) ?? null
    : null;

  const changeLayoutGently = useCallback(() => setIncrementalLayoutVersion((version) => version + 1), []);

  const hideNodes = useCallback((ids: string[]) => {
    changeLayoutGently();
    setRemovedNodeIds((current) => new Set([...current, ...ids]));
    setSelectedId(null);
    setSelectedIds(new Set());
  }, [changeLayoutGently]);

  const changeStops = useCallback((next: string[]) => {
    changeLayoutGently();
    setStops(next);
  }, [changeLayoutGently]);

  const toggleSwapNodes = useCallback((on: boolean) => {
    changeLayoutGently();
    setSwapNodes(on);
  }, [changeLayoutGently, setSwapNodes]);

  const toggleMergeSwaps = useCallback((on: boolean) => {
    changeLayoutGently();
    setMergeSwaps(on);
  }, [changeLayoutGently, setMergeSwaps]);

  const hideTxs = useCallback((hashes: string[]) => {
    changeLayoutGently();
    setHiddenTxs((current) => new Set([...current, ...hashes.map((hash) => hash.toLowerCase())]));
    setSelectedLinkId(null);
  }, [changeLayoutGently]);

  const changeGroups = useCallback((next: GraphGroup[]) => {
    setGroups((current) => {
      const visibilityChanged = current.length !== next.length
        || current.some((group, index) => group.hidden !== next[index]?.hidden || group.id !== next[index]?.id);
      if (visibilityChanged) changeLayoutGently();
      return next;
    });
  }, [changeLayoutGently]);

  const groupItems = useCallback((target: string | { name: string }, nodes: string[], txs: string[]) => {
    setGroups((current) => addToGroup(current, target, nodes, txs.map((hash) => hash.toLowerCase())));
    setNotice(typeof target === 'string' ? 'Added to the group.' : `Group “${target.name.trim() || 'new'}” created.`);
  }, []);

  const selectedNode = selectedId ? (model.byId.get(selectedId) ?? entitiesModel.byId.get(selectedId) ?? null) : null;
  const selectedLink = selectedLinkId
    ? (model.links.find((link) => link.id === selectedLinkId) ?? entitiesModel.links.find((link) => link.id === selectedLinkId) ?? null)
    : null;
  const txScope = useMemo(() => {
    const links = sheetLinkScope
      ? model.links.filter((link) => link.id === sheetLinkScope)
      : sheetScope ? (model.linksByNode.get(sheetScope) ?? []) : null;
    if (links === null) return null;
    return {
      label: sheetLinkScope ? 'Selected transfer' : addressName(sheetScope ?? '', 8, 6),
      hashes: [...new Set(links.flatMap((link) => link.txs.map((tx) => tx.tx_hash)))],
    };
  }, [model, sheetLinkScope, sheetScope]);
  const hasGraph = model.nodes.length > 0;
  const canvasAddresses = useMemo(() => model.nodes.map((node) => node.id).filter(isAddressNode), [model]);
  const applyStoredLabels = useCallback((stored: SourcedLabel[]) => {
    if (stored.length === 0) return;
    const byAddress = new Map<string, AddressLabel[]>();
    for (const label of stored) {
      const key = label.address.toLowerCase();
      const list = byAddress.get(key) ?? [];
      list.push({ value: label.value, source: label.source, warning: label.warning });
      byAddress.set(key, list);
    }
    updateGraphs((current) => {
      let changed = false;
      const nodes = current.nodes.map((node) => {
        const fresh = byAddress.get(node.address.toLowerCase());
        if (!fresh) return node;
        const answered = new Set(fresh.map((label) => label.source));
        const same = (a: AddressLabel, b: AddressLabel) => a.value === b.value && a.source === b.source;
        const merged = node.labels.flatMap((known) => {
          const next = fresh.find((label) => same(label, known));
          if (next) return [!!known.warning === !!next.warning ? known : next];
          return answered.has(known.source) ? [] : [known];
        });
        for (const label of fresh) if (!merged.some((known) => same(known, label))) merged.push(label);
        if (merged.length === node.labels.length && merged.every((label, index) => label === node.labels[index])) return node;
        changed = true;
        return { ...node, labels: merged };
      });
      return changed ? { ...current, nodes } : current;
    });
  }, [updateGraphs]);
  const selectedAddressIds = useMemo(() => [...selectedIds].filter((id) => isAddressNode(id) && model.byId.has(id)), [selectedIds, model]);
  const labelFetch = useLabelFetch({
    chainId,
    signedIn: !!account.me && !publicView,
    auto: autoFetchLabels,
    canvasAddresses,
    onStored: applyStoredLabels,
  });
  const tasks = useTasks({
    enabled: chainsLoaded && chains.length > 0,
    watching: tasksOpen,
    scans: monitor.scans,
    builds: monitor.builds,
    labelError: labelFetch.error,
    loading: loading ? { chainId, key: activeScan ? `scan:${activeScan.id}` : activeBuild ? `build:${activeBuild.id}` : null } : null,
  });

  const inspectorOpen = !!selectedNode || selectedIds.size > 1 || !!selectedLink || inspectorKept || pinned.includes('inspector');
  const openWindows: string[] = [
    ...(graphView ? [CANVAS_WINDOW.graph] : []),
    ...(timeline ? [CANVAS_WINDOW.timeline] : []),
    ...(entitiesShown ? [CANVAS_WINDOW.entities] : []),
    ...openPanels,
    ...(inspectorOpen ? ['inspector'] : []),
    ...(monitorOpen ? ['monitor'] : []),
    ...(tasksOpen ? ['tasks'] : []),
    ...(labelTableOpen && account.me ? ['labeltable'] : []),
    ...(sheetOpen ? ['transactions'] : []),
    ...(rawGraphOpen ? ['rawgraph'] : []),
    ...(rawGraphOpen && rawDetails ? ['rawnode'] : []),
    ...(rawFocus ? ['rawtx'] : []),
    ...(relationFocus && account.me ? ['relation'] : []),
    ...viewPanels.filter((kind) => kind !== 'entities' || entitiesAvailable).map((kind) => VIEW_PANEL_ID[kind]),
  ];
  openWindowsRef.current = openWindows;
  const toggleWindow = (id: string, isOpen: boolean, open: () => void, close: () => void) => {
    if (isOpen && isShown(dockStore.getState(), new Set(openWindows), id)) {
      close();
      return;
    }
    open();
    dockStore.dispatch({ type: 'activate', id, reveal: true });
  };
  const panelItem = (id: WorkspacePanel, label: string, icon: React.ReactNode, extra: Partial<RailEntry & object> = {}): RailEntry => ({
    id: `panel-${id}`,
    label,
    icon,
    active: openPanels.includes(id),
    keys: hotkeyLabel(`panel-${id}` as HotkeyId) || undefined,
    onClick: () => toggleWindow(id, openPanels.includes(id), () => openPanel(id), () => closePanel(id)),
    ...extra,
  });
  const annotationTools: Array<[AnnotationTool, string, React.ReactNode, string?]> = [
    ['select', 'Select', <IconPointer key="select" />, 'V'],
    ['text', 'Text', <IconText key="text" />, 'T'],
    ['arrow', 'Arrow', <IconArrow key="arrow" />, 'A'],
    ['line', 'Line', <IconLine key="line" />],
    ['rectangle', 'Rectangle', <IconRectangle key="rectangle" />, 'R'],
    ['diamond', 'Diamond', <IconDiamond key="diamond" />, 'D'],
    ['ellipse', 'Ellipse', <IconEllipse key="ellipse" />, 'O'],
    ['pencil', 'Pencil', <IconPencil key="pencil" />, 'P'],
  ];
  const labelCycle: Record<LabelMode, LabelMode> = { auto: 'all', all: 'none', none: 'auto' };
  const editable = !canvas || canEditCanvas(canvas);
  const canvasStatus = autosaveFailed
    ? 'autosave failed'
    : saveState === 'saving'
      ? 'saving…'
      : lastAutosave && saveState !== 'clean'
        ? `autosaved ${formatRelative(Date.parse(lastAutosave) / 1000)}`
        : saveState === 'clean'
          ? 'saved'
          : null;
  const accountOn = !!account.config?.enabled;
  const displayModes = (['addresses', 'entities'] as DisplayMode[])
    .filter((mode) => mode !== 'entities' || entitiesAvailable)
    .map((mode) => ({
      id: mode,
      title: DISPLAY_TITLE[mode],
      hint: {
        addresses: 'Every address is a node',
        entities: 'The addresses of one entity collapse into a single node',
      }[mode],
      icon: mode === 'entities' ? <IconBuilding /> : <IconPointer />,
    }));
  const railGroups: RailGroup[] = [
    {
      id: 'investigate',
      label: 'Investigate',
      icon: <IconSearch />,
      active: openPanels.includes('case') || openPanels.includes('addresses') || openPanels.includes('advanced') || openPanels.includes('timeline') || openPanels.includes('filters') || openPanels.includes('groups') || openPanels.includes('entities') || openPanels.includes('registry') || openPanels.includes('claims') || openPanels.includes('labelsrc') || openPanels.includes('interplay') || openPanels.includes('risk') || openPanels.includes('smartimport'),
      badge: filterActivity.activeFilterCount + groups.length + (removedNodeIds.size > 0 || hiddenTxs.size > 0 ? 1 : 0),
      items: [
        ...(accountOn && account.me && !publicView
          ? [panelItem('case', 'Case', <IconFolder />, { keys: hotkeyLabel('case'), badge: openCase.data?.info.open_checks ?? 0 }), { id: 'case-screen', label: 'All cases', icon: <IconFolder />, keys: hotkeyLabel('case-screen'), active: caseScreen, onClick: () => setCaseScreen(true) }, 'separator'] as RailEntry[]
          : []),
        panelItem('addresses', 'Addresses', <IconSearch />),
        ...(screenerChain
          ? [panelItem('smartimport', 'Smart import', <IconImport />)]
          : []),
        panelItem('advanced', 'Block range', <IconFit />),
        panelItem('timeline', 'Show blocks', <IconTimeline />),
        panelItem('filters', 'Filters', <IconFilter />, { badge: filterActivity.activeFilterCount }),
        panelItem('groups', 'Groups & hidden', <IconGroups />, { badge: groups.length + (removedNodeIds.size > 0 || hiddenTxs.size > 0 ? 1 : 0) }),
        ...(accountOn && account.me && !publicView
          ? [
              'separator',
              panelItem('entities', 'Entities on canvas', <IconBuilding />, { badge: graphEntities.data?.suggestions.length ?? 0 }),
              panelItem('registry', 'Entity registry', <IconBuilding />, { keys: hotkeyLabel('entities') }),
              panelItem('claims', 'Review queue', <IconInbox />, { keys: hotkeyLabel('claims') }),
              panelItem('labelsrc', 'Label sources', <IconTag />),
              panelItem('interplay', 'Interplay', <IconUsers />),
            ] as RailEntry[]
          : []),
        panelItem('risk', 'Risk and exposure', <IconPulse />, { badge: (taintLayer ?? response)?.taint?.risk?.verdicts.length ?? 0 }),
        'separator',
        { id: 'find', label: 'Find wallet', icon: <IconSearch />, keys: hotkeyLabel('find'), disabled: !hasGraph, onClick: () => setCanvasSearchOpen(true) },
        {
          id: 'transactions',
          label: 'Transactions',
          icon: <IconRows />,
          keys: hotkeyLabel('transactions'),
          active: sheetOpen,
          onClick: () => toggleWindow('transactions', sheetOpen, () => {
            setSheetScope(null);
            setSheetLinkScope(null);
            setSheetOpen(true);
          }, () => setSheetOpen(false)),
        },
        ...(entitiesAvailable
          ? [{ id: 'entity-view', label: 'Entity view', icon: <IconUsers />, active: entitiesView, onClick: () => showCanvas('entities', !entitiesView) }]
          : []),
        {
          id: 'rawgraph',
          label: 'Raw graph',
          icon: <IconGraph />,
          active: rawGraphOpen,
          onClick: () => toggleWindow('rawgraph', rawGraphOpen, () => setRawGraphOpen(true), () => setRawGraphOpen(false)),
        },
      ],
    },
    {
      id: 'view',
      label: 'View',
      icon: <IconEye />,
      active: openPanels.includes('focus') || openPanels.includes('legend') || openPanels.includes('stats') || openPanels.includes('tls'),
      items: [
        { id: 'zoom-in', label: 'Zoom in', icon: <IconZoomIn />, keys: hotkeyLabel('zoom-in'), disabled: !hasGraph, onClick: () => graph.current?.zoomBy(1.35) },
        { id: 'zoom-out', label: 'Zoom out', icon: <IconZoomOut />, keys: hotkeyLabel('zoom-out'), disabled: !hasGraph, onClick: () => graph.current?.zoomBy(1 / 1.35) },
        { id: 'fit', label: 'Fit to view', icon: <IconFit />, keys: 'F', disabled: !hasGraph, onClick: () => graph.current?.fit() },
        'separator',
        { id: 'freeze', label: frozen ? 'Resume layout' : 'Freeze layout', icon: <IconFreeze />, keys: 'Space', active: frozen, disabled: !hasGraph, onClick: () => setFrozen(!frozen) },
        { id: 'unpin', label: 'Unpin dragged nodes', icon: <IconUnpin />, keys: hotkeyLabel('unpin'), disabled: !hasGraph, onClick: () => graph.current?.unpinAll() },
        { id: 'mark-selection', label: 'Mark selection', icon: <IconPin />, keys: hotkeyLabel('mark-selection'), hint: 'Keep the selected nodes and edges green; marking them again unmarks', disabled: !hasGraph || (selectedIds.size === 0 && selectedLinkIds.size === 0), onClick: toggleMark },
        { id: 'clear-marks', label: 'Clear marks', icon: <IconUnpin />, disabled: !hasMarks, onClick: () => setMarked({ nodes: new Set(), links: new Set() }) },
        'separator',
        ...VIEW_KINDS.filter((kind) => kind !== 'entities' || entitiesAvailable).map((kind): RailEntry => ({ id: VIEW_PANEL_ID[kind], label: VIEW_PANEL_TITLE[kind], icon: <IconSettings />, active: viewPanels.includes(kind), onClick: () => toggleWindow(VIEW_PANEL_ID[kind], viewPanels.includes(kind), () => openViewPanel(kind), () => closeViewPanel(kind)) })),
        'separator',
        panelItem('focus', 'Focus…', <IconFocus />, { active: openPanels.includes('focus') || focus.enabled }),
        panelItem('legend', 'Legend', <IconLegend />),
        panelItem('stats', 'Graph stats', <IconOverview />),
        panelItem('tls', 'IP links', <IconTarget />),
      ],
    },
    {
      id: 'annotate',
      label: 'Annotate',
      icon: <IconPencil />,
      active: annotationTool !== 'select' || openPanels.includes('draw'),
      items: [
        ...annotationTools.map(([tool, label, icon, keys]): RailEntry => ({
          id: `tool-${tool}`,
          label,
          icon,
          keys,
          active: annotationTool === tool,
          disabled: !hasGraph,
          onClick: () => setAnnotationTool(tool),
        })),
        'separator',
        panelItem('draw', 'Drawing style…', <IconSettings />),
      ],
    },
    {
      id: 'export',
      label: 'Export',
      icon: <IconDownload />,
      items: [
        { id: 'report', label: 'Report… PDF, HTML, Markdown', icon: <IconOverview />, disabled: !hasGraph, onClick: () => setReportMode('report') },
        { id: 'data', label: 'Export data… CSV, JSON', icon: <IconJson />, disabled: !hasGraph, onClick: () => setReportMode('data') },
        { id: 'png', label: 'Picture of the graph, PNG', icon: <IconDownload />, keys: hotkeyLabel('export-png'), disabled: !hasGraph, onClick: () => graph.current?.exportPng('ledgerscope.png') },
        { id: 'json', label: 'Whole canvas as JSON', icon: <IconJson />, keys: hotkeyLabel('export-json'), disabled: !hasGraph, onClick: exportJson },
      ],
    },
    ...(accountOn && (account.me || publicView)
      ? [{
          id: 'canvas',
          label: 'Canvas',
          icon: <IconFolder />,
          dot: !canvas ? 'bg-text-muted opacity-60' : saveState === 'clean' ? 'bg-good' : saveState === 'error' || autosaveFailed ? 'bg-critical' : 'bg-series-focus',
          header: publicView
            ? 'Read-only shared canvas'
            : canvas
              ? `${canvas.title} · v${canvas.version}${canvasStatus ? ` · ${canvasStatus}` : ''}${canvas.frozen ? ' · case closed, read only' : canvas.access === 'view' ? ' · view only' : ''}`
              : 'Unsaved canvas',
          items: publicView
            ? [{ id: 'new', label: 'New empty canvas', icon: <IconNewCanvas />, onClick: newEmptyCanvas } as RailEntry]
            : [
                { id: 'new', label: 'New empty canvas', icon: <IconNewCanvas />, onClick: newEmptyCanvas },
                'separator',
                { id: 'save', label: canvas ? 'Save' : 'Save…', icon: <IconSave />, keys: 'Ctrl+S', disabled: !editable || saveState === 'saving' || (canvas !== null && saveState === 'clean'), onClick: () => void save() },
                { id: 'snapshot', label: 'Snapshot…', icon: <IconSnapshot />, keys: hotkeyLabel('snapshot'), disabled: !editable || !canvas || saveState === 'saving', onClick: () => setDialog('snapshot') },
                { id: 'share', label: 'Share…', icon: <IconShare />, disabled: canvas?.access !== 'manage', onClick: () => { setShareTarget(canvas); setDialog('share'); } },
                'separator',
                { id: 'browse', label: 'Canvases…', icon: <IconFolder />, keys: hotkeyLabel('canvases'), onClick: () => setDialog('canvases') },
              ],
        } as RailGroup]
      : []),
    {
      id: 'network',
      label: 'Network',
      icon: <IconPulse />,
      dot: HEALTH_DOT[monitor.health],
      active: monitorOpen,
      items: [
        { id: 'monitor', label: 'RPC monitor', icon: <IconPulse />, keys: hotkeyLabel('monitor'), active: monitorOpen, hint: HEALTH_TITLE[monitor.health], onClick: () => toggleWindow('monitor', monitorOpen, () => setMonitorOpen(true), () => setMonitorOpen(false)) },
        ...(accountOn && account.me
          ? [
              ...(account.config?.personal_rpc ? [{ id: 'rpc', label: 'My RPC nodes', icon: <IconServer />, keys: hotkeyLabel('rpc'), onClick: () => accountAction('rpc') } as RailEntry] : []),
              { id: 'tls-deanon', label: 'TLS deanon', icon: <IconTarget />, keys: hotkeyLabel('tls-deanon'), onClick: () => accountAction('tls') } as RailEntry,
            ]
          : []),
      ],
    },
    {
      id: 'tasks',
      label: 'Tasks',
      icon: <IconInbox />,
      badge: tasks.running.length,
      active: tasksOpen,
      items: [
        { id: 'tasks', label: 'Background tasks', icon: <IconInbox />, active: tasksOpen, onClick: () => toggleWindow('tasks', tasksOpen, () => setTasksOpen(true), () => setTasksOpen(false)) },
      ],
    },
    ...(accountOn && account.me
      ? [{
          id: 'registry',
          label: 'Registry & team',
          icon: <IconBuilding />,
          items: [
            { id: 'registry-settings', label: 'Registry settings', icon: <IconSettings />, keys: hotkeyLabel('registry'), onClick: () => accountAction('registry') },
            'separator',
            { id: 'label-manager', label: 'Label manager', icon: <IconRows />, active: labelTableOpen, onClick: () => toggleWindow('labeltable', labelTableOpen, () => setLabelTableOpen(true), () => setLabelTableOpen(false)) },
            { id: 'my-labels', label: 'My labels', icon: <IconTag />, keys: hotkeyLabel('labels-mine'), onClick: () => accountAction('labels') },
            { id: 'exchange', label: 'Import and export', icon: <IconDownload />, onClick: () => setDialog('exchange') },
            { id: 'teams', label: 'Teams', icon: <IconUsers />, keys: hotkeyLabel('teams'), onClick: () => accountAction('teams') },
          ],
        } as RailGroup]
      : []),
  ];

  const clearSelection = () => {
    setInspectorKept(false);
    setSelectedLinkId(null);
    setSelectedId(null);
    setSelectedIds(new Set());
  };
  const showTransactions = (nodeScope: string | null, linkScope: string | null) => {
    dismissPanels();
    setSheetScope(nodeScope);
    setSheetLinkScope(linkScope);
    setSheetOpen(true);
    dockStore.dispatch({ type: 'activate', id: 'transactions', reveal: true });
  };

  const renderWorkspace = (panel: WorkspacePanel) => (
    <WorkspacePanelBody
      panel={panel}
      model={model}
      innerUnknown={wholeResponse?.inner_unknown}
      roots={roots}
      maxDepth={limits.maxDepth}
      filters={filterState}
      onFiltersChange={setFilterState}
      search={search}
      onSearchChange={setSearch}
      matchCount={searchMatches.size}
      onResetFilters={resetFilters}
      onRootRemove={removeRoot}
      onRootDepthChange={changeDepth}
      onSelect={(id) => setSelectedId(id)}
      onDone={() => {
        if (!isPinned(panel)) closePanel(panel);
      }}
      onCenter={(id) => graph.current?.centerOn(id)}
      labelMode={labelMode}
      onLabelModeChange={setLabelMode}
      timelinePanel={panel !== 'timeline' ? null : visibleResponse && visibleResponse.edges.length > 0 ? (
        <Timeline
          edges={visibleResponse.edges}
          window={filterState.window}
          onWindowChange={(window) => setFilterState((current) => ({ ...current, window }))}
        />
      ) : (
        <p className="m-0 p-3 text-xs leading-relaxed text-text-muted">Build a graph to filter it by block range.</p>
      )}
      focusPanel={panel === 'focus' && (
        <FocusControl
          inline
          settings={focus}
          onChange={changeFocus}
          bright={focusResult?.nodes.size ?? null}
          total={model.nodes.length}
          disabled={!hasGraph}
          dimmedCount={dimmed.size}
          selectedCount={selectedIds.size}
          onDimSelected={() => dimNodes([...selectedIds], true)}
          onUndimSelected={() => dimNodes([...selectedIds], false)}
          onClearDimmed={() => setDimmed(new Set())}
        />
      )}
      entitiesPanel={panel === 'entities' && (
        <EntitiesPanel
          state={graphEntities}
          edges={visibleResponse?.edges ?? []}
          outlines={showEntityOutlines}
          onToggleOutlines={() => setShowEntityOutlines((value) => !value)}
          outlinedEntities={outlinedEntityIds}
          onToggleEntityOutline={toggleEntityOutline}
          plainEntities={plainEntityIds}
          onTogglePlain={toggleEntityPlain}
          hiddenEntities={hiddenEntityIds}
          onToggleHidden={toggleEntityHidden}
          onCanvas={addressIds}
          signedIn={!!account.me && !publicView}
          onHighlight={highlightAddresses}
          onUnhighlight={unhighlightAddresses}
          isHighlighted={isHighlighted}
          valueAddresses={valueAddresses}
          onOpen={openEntity}
          onCenter={(id) => {
            const target = collapsed ? graphEntities.owner.get(id) : null;
            graph.current?.centerOn(target ? entityNodeId(target.id) : id);
          }}
        />
      )}
      interplayPanel={panel === 'interplay' && (
        <InterplayPanel
          chainId={chainId}
          edges={chainEdges}
          onScan={scanInterplay}
          signedIn={!!account.me && !publicView}
          entityMembers={entityMembers}
          onHighlight={highlightAddresses}
        />
      )}
      registryPanel={panel === 'registry' && account.me && (
        <EntityRegistryPanel
          key={entityTarget ?? 'list'}
          me={account.me}
          chains={chains}
          defaultChain={chainId}
          initialEntity={entityTarget}
          onFocusAddress={focusRegistryAddress}
          canvas={{ valueAddresses, isHighlighted, onHighlight: highlightAddresses, onUnhighlight: unhighlightAddresses, selectedEntities, plainEntities: plainEntityIds, onTogglePlain: toggleEntityPlain }}
        />
      )}
      casePanel={panel === 'case' && account.me && !publicView && (
        <CasePanel me={account.me} current={openCase} canvas={canvas} chains={chains} onOpenCanvas={(id, focus) => void openCaseCanvas(id, focus)} onPlaced={placeCanvas} onHandedOver={handedOver} onScreen={() => setCaseScreen(true)} chainId={chainId} selected={selectedAddressIds} />
      )}
      riskPanel={panel === 'risk' && (
        <RiskPanel
          taint={(taintLayer ?? response)?.taint ?? null}
          edges={(taintLayer ?? response)?.edges ?? []}
          me={publicView ? null : account.me}
          chainId={chainId}
          selected={selectedAddressIds}
          onHighlight={highlightAddresses}
        />
      )}
      claimsPanel={panel === 'claims' && account.me && <ClaimsPanel me={account.me} onOpenEntity={openEntity} />}
      labelSourcesPanel={panel === 'labelsrc' && account.me && <LabelSourcesPanel chains={chains} chainId={chainId} canvasAddresses={canvasAddresses} selectedAddresses={selectedAddressIds} labelFetch={labelFetch} />}
      smartImportPanel={panel === 'smartimport' && (screenerChain ? (
        <SmartImportPanel
          key={screenerChain.chain_id}
          chain={screenerChain}
          initialAddress={selectedId && isAddressNode(selectedId) ? selectedId : null}
          head={blockLimits.head}
          maxBlocks={limits.maxBlocks}
          currentRanges={ranges}
          hasRoots={roots.length > 0}
          busy={loading}
          onImport={importFromScreener}
        />
      ) : (
        <p className="m-0 px-3 py-4 text-xs text-text-muted">This chain has no activity screener, so Smart import is not available on it.</p>
      ))}
      rpcPanel={panel === 'rpc' && account.me && (
        <RpcNodesPanel chains={chains} chainId={chainId} curator={account.me.registry_curator ?? false} sealed={account.config?.rpc_secrets ?? false} />
      )}
      drawPanel={panel === 'draw' && <AnnotatePanel tool={annotationTool} style={annotationStyle} onStyleChange={setAnnotationStyle} />}
      advancedPanel={panel === 'advanced' && (
        <BlockRangePanel
          ranges={ranges}
          activeIndex={activeRange}
          coverage={coverage}
          histogram={histogram}
          limits={blockLimits}
          onActiveChange={setActiveRange}
          onRangesChange={setRanges}
          onApply={() => void run()}
          onLatest={async () => {
            try {
              return (await fetchHead(chainId ?? undefined)).head;
            } catch (cause) {
              setNotice(`No node told the newest block: ${errorText(cause)}`);
              return null;
            }
          }}
          applyDisabled={loading}
        />
      )}
      labelFetch={account.me && !publicView && chainId !== null ? {
        selected: selectedAddressIds.length,
        count: canvasAddresses.length,
        busy: labelFetch.progress.running,
        onFetch: () => void labelFetch.fetchLabels(selectedAddressIds.length > 0 ? selectedAddressIds : canvasAddresses, { force: true }),
      } : undefined}
      addressesForm={panel === 'addresses' && (
        <AddressForm
          chain={chain}
          chains={chains}
          roots={roots}
          maxRoots={limits.maxRoots}
          onSubmit={submitFromTopBar}
          loading={loading || buildingFromId !== null}
        />
      )}
      ipLinks={tlsLinks.byAddress}
      groupsPanel={panel === 'groups' && (
        <GroupsPanel
          groups={groups}
          canMakeEntity={!!account.me && !publicView && chainId !== null}
          onMakeEntity={(group) => void entityFromGroup(group)}
          edges={response?.edges ?? []}
          selection={[...selectedIds]}
          hiddenNodes={removedNodeIds}
          hiddenTxs={hiddenTxs}
          onGroupsChange={changeGroups}
          onCreateFromSelection={(name) => groupItems({ name }, [...selectedIds], [])}
          onSelectMembers={(ids) => selectMany(new Set(ids.filter((id) => model.byId.has(id))))}
          onShowNode={(id) => {
            changeLayoutGently();
            setRemovedNodeIds((current) => {
              const next = new Set(current);
              next.delete(id);
              return next;
            });
          }}
          onShowAllNodes={() => {
            changeLayoutGently();
            setRemovedNodeIds(new Set());
          }}
          onShowAllTxs={() => {
            changeLayoutGently();
            setHiddenTxs(new Set());
          }}
        />
      )}
    />
  );

  const caseComments = (target: { address?: string; txHash?: string }) => (account.me && !publicView && openCase.data && chainId !== null && (
    <TargetComments
      current={openCase}
      me={account.me}
      canvasId={canvas?.id ?? null}
      chainId={chainId}
      onOpenCanvas={(id, focus) => void openCaseCanvas(id, focus)}
      {...target}
    />
  ));

  const renderInspector = () => {
    if (selectedIds.size > 1) {
      return (
        <MultiInspector
          ids={selectedIds}
          model={model}
          chainId={chainId}
          me={account.me}
          accountsEnabled={!!account.config?.enabled}
          readOnly={publicView}
          groups={groups}
          scanning={loading || buildingFromId !== null}
          scannable={[...selectedIds].filter((id) => (isAddressNode(id) || isRemotePlace(id)) && !roots.some((root) => root.address === id)).length}
          fadedCount={[...selectedIds].filter((id) => dimmed.has(id)).length}
          onSignIn={() => setDialog('auth')}
          onOpenEntity={openEntity}
          onRegistryChanged={(address, info) => updateGraphs((graph) => withRegistryLabel(graph, address, info))}
          onLabelsChanged={(fresh) => updateGraphs((graph) => withUserLabels(graph, fresh))}
          onIsolate={(id) => select(id)}
          onDeselect={(id) => {
            const next = new Set(selectedIds);
            next.delete(id);
            setSelectedIds(next);
            setSelectedId(next.size === 1 ? [...next][0] : null);
          }}
          onPickTag={(tag) => setFilterState((current) => ({ ...current, tag }))}
          onGroup={(target) => groupItems(target, [...selectedIds], [])}
          onFade={() => dimNodes([...selectedIds], true)}
          onRestore={() => dimNodes([...selectedIds], false)}
          onScan={() => void scanFromSelected()}
          onTrace={publicView ? undefined : () => setTraceSeeds(seedsOf([...selectedIds]))}
          onRemove={removeSelected}
          onClear={clearSelection}
        />
      );
    }
    const selectedEntity = selectedNode ? entityIdOf(selectedNode.id) : null;
    if (selectedNode && selectedEntity) {
      const graphEntity = graphEntities.byId.get(selectedEntity);
      const members = entityMembers.get(selectedEntity) ?? [];
      return (
        <div className="grid gap-2 p-3 text-xs" aria-label="Entity details">
          <div>
            <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">Entity · {graphEntity?.entity.kind.replace('_', ' ') ?? 'registry'}</span>
            <div className="mt-1 text-sm font-semibold">{mainLabel(selectedNode.id) ?? graphEntity?.entity.name ?? selectedNode.systemLabels[0]?.value}</div>
            <div className="mt-0.5 text-text-muted">{members.length} addresses on the canvas · {selectedNode.inCount + selectedNode.outCount} transfers</div>
          </div>
          {graphEntity && graphEntity.facts.length > 0 && (
            <ul className="m-0 grid list-none gap-0.5 p-0 text-[11px]">
              {graphEntity.facts.map((fact) => (
                <li key={fact.id}><span className="text-text-muted">{fact.field}:</span> {fact.redacted ? 'hidden' : fact.value}</li>
              ))}
            </ul>
          )}
          <Button
            variant="primary"
            onClick={() => {
              setDisplayMode('addresses');
              window.requestAnimationFrame(() => selectMany(new Set(members)));
            }}
          >
            Show its addresses
          </Button>
          {!publicView && <Button disabled={tracing} onClick={() => setTraceSeeds(members)}>Trace funds…</Button>}
          <Button onClick={() => openEntity(selectedEntity)}>Open in registry</Button>
          <Button variant="ghost" onClick={() => showTransactions(selectedNode.id, null)}>Transactions</Button>
        </div>
      );
    }
    if (selectedNode?.kind === 'swap') {
      const swaps = swapsOf([...(model.linksByNode.get(selectedNode.id) ?? []), ...(entitiesModel.linksByNode.get(selectedNode.id) ?? [])]);
      if (swaps.length > 0) {
        return <SwapInspector key={selectedNode.id} swaps={swaps} onSelect={(id) => select(trailAlias(id))} onRaw={openRawTx} onHide={hideTxs} />;
      }
    }
    const crossing = selectedNode ? crossingOf(wholeResponse, selectedNode.id) : null;
    if (selectedNode && crossing) {
      return (
        <div className="grid gap-2 p-3 text-xs" aria-label="Bridge transfer details">
          <CrossingCard crossing={crossing} chains={chains} amounts={crossingAmounts(wholeResponse, crossing)} />
          <Button variant="ghost" onClick={() => showTransactions(selectedNode.id, null)}>Transactions</Button>
          <Button variant="ghost" onClick={() => hideNodes([selectedNode.id])}><IconEyeOff size={14} /> Hide</Button>
        </div>
      );
    }
    if (selectedNode) {
      const local = isAddressNode(selectedNode.id);
      const place = placeOf(selectedNode.id);
      return (
        <DetailsDrawer
          node={selectedNode}
          bridge={bridges.get(selectedNode.id)}
          model={model}
          onSelect={select}
          onBuildFromHere={() => void buildFromHere(selectedNode.id)}
          buildingFromHere={buildingFromId === selectedNode.id}
          buildFromHereDisabled={
            (!local && place.chain === null) || loading || roots.some((root) => root.address === selectedNode.id && root.depth >= limits.maxDepth)
          }
          buildFromHereLabel={roots.some((root) => root.address === selectedNode.id) ? 'Go one step further' : 'Build from here'}
          buildFromHereHint={
            !local && place.chain === null
              ? 'Only an address can be a root.'
              : roots.some((root) => root.address === selectedNode.id && root.depth >= limits.maxDepth)
                ? 'This root is already at the largest depth.'
                : roots.some((root) => root.address === selectedNode.id)
                  ? 'Already a root: this loads one more step from it.'
                  : null
          }
          buildFeedback={
            buildFeedback?.nodeId === selectedNode.id
              ? { kind: buildFeedback.kind, message: buildFeedback.message }
              : null
          }
          onCenter={(id) => graph.current?.centerOn(id)}
          onShowTransactions={() => showTransactions(selectedNode.id, null)}
          onTrace={publicView || (!local && place.chain === null) ? undefined : () => setTraceSeeds([selectedNode.id])}
          tracing={tracing}
          chain={place.chain === null ? chain : chains.find((item) => item.chain_id === place.chain) ?? null}
          actionsSlot={(
            <div className="mt-2 grid gap-1.5 border-t border-hairline pt-2">
              <GroupPicker groups={groups} onPick={(target) => groupItems(target, [selectedNode.id], [])} />
              <Button variant="ghost" className="px-2" title="Alt+Shift+Click on the canvas does the same" onClick={() => select(selectedNode.id, 'neighborhoodAdd')}>
                Select with its counterparties
              </Button>
              {isAddressNode(selectedNode.id) && (
                <Button variant="ghost" className="px-2" disabled={stops.length >= MAX_STOPS || stops[stops.length - 1] === selectedNode.id} title="Adds the address to the end of the path in the view settings" onClick={() => { changeStops([...stops, selectedNode.id]); setTrailShown(true); }}>
                  Add to the path
                </Button>
              )}
              <div className="grid grid-cols-2 gap-1.5">
                <Button variant="ghost" className="px-2" onClick={() => dimNodes([selectedNode.id], !dimmed.has(selectedNode.id))}>
                  <IconFocus size={14} /> {dimmed.has(selectedNode.id) ? 'Restore' : 'Fade'}
                </Button>
                <Button variant="ghost" className="px-2" onClick={() => hideNodes([selectedNode.id])}>
                  <IconEyeOff size={14} /> Hide
                </Button>
              </div>
            </div>
          )}
          onPickTag={(tag) => setFilterState((current) => ({ ...current, tag }))}
          labelsSlot={account.config?.enabled && local ? (
            <>
              {isAddressNode(selectedNode.id) && caseComments({ address: selectedNode.id })}
              <NodeRegistry
                me={account.me}
                chainId={chainId}
                address={selectedNode.id}
                labelName={selectedNode.systemLabels.find((label) => !label.warning && label.source !== 'entity' && !label.source.startsWith(REGISTRY_SOURCE))?.value.trim() || null}
                readOnly={publicView}
                onOpenEntity={openEntity}
                      onChanged={(address, info) => updateGraphs((graph) => withRegistryLabel(graph, address, info))}
              />
              <NodeLabels
                me={account.me}
                chainId={chainId}
                address={selectedNode.id}
                readOnly={publicView}
                onSignIn={() => setDialog('auth')}
                onChanged={(address, labels) => updateGraphs((graph) => withUserLabels(graph, new Map([[address.toLowerCase(), labels]])))}
              />
            </>
          ) : null}
        />
      );
    }
    if (selectedLink) {
      return (
        <EdgeInspector
          link={selectedLink}
          bridge={shownBridgeLinks.get(selectedLink.id)}
          crossingSlot={chainId !== null && !publicView && <BridgeCrossing key={selectedLink.id} chainId={chainId} chains={chains} txs={selectedLink.txs} />}
          groups={groups}
          onGroup={(target) => groupItems(target, [], selectedLink.txs.map((tx) => tx.tx_hash))}
          onHide={() => hideTxs(selectedLink.txs.map((tx) => tx.tx_hash))}
          onPickTag={(tag) => setFilterState((current) => ({ ...current, tag }))}
          onShowTransactions={() => showTransactions(null, selectedLink.id)}
          onRaw={openRawTx}
          caseSlot={selectedLink.count === 1 && selectedLink.txs[0] ? caseComments({ txHash: selectedLink.txs[0].tx_hash }) : null}
        />
      );
    }
    return (
      <p className="m-0 p-4 text-xs leading-relaxed text-text-muted">Select a node or a transfer to see its details here.</p>
    );
  };

  const renderCanvas = (layout: CanvasKind, copy: number) => {
    const main = layout === 'graph';
    const entities = layout === 'entities';
    const view = views[layout];
    return (
      <div className="absolute inset-0" onPointerDownCapture={() => { focusedCanvas.current = layout; focusedCopy.current = copy; setActiveView(layout); }}>
        <GraphCanvas
          model={main ? model : entities ? entitiesModel : timelineModel}
          networks={main && allNetworks ? networks : null}
          palette={palette}
          selectedId={selectedId}
          selectedIds={selectedIds}
          selectedLinkIds={selectedLinkIds}
          marked={shownMarks}
          nodeColors={view.entityColors ? entityNodeColors : null}
          splitOutlines={view.splitOutlines}
          nodeLabels={entities ? entitiesLabels : nodeLabels}
          annotationTool={main ? annotationTool : 'select'}
          annotations={main ? annotations : NO_ANNOTATIONS}
          onAnnotationsChange={main ? setAnnotations : ignoreAnnotations}
          annotationStyle={annotationStyle}
          searchMatches={searchMatches}
          deanon={tlsLinks.score}
          bridges={bridges}
          ipLinks={tlsLinks.byAddress}
          entityInfo={entities ? entitiesInfo : nodeEntities}
          labelMode={view.labelMode}
          showGrid
          showFlow={view.showFlow}
          frozen={frozen}
          incrementalLayoutVersion={incrementalLayoutVersion}
          restoredLayoutVersion={main ? restoredLayoutVersion : 0}
          groups={entities ? entitiesGroups : main ? graphGroups : timelineGroups}
          fade={entities ? entitiesFade : fade}
          showTransfers={view.showTransfers}
          activeEntityLink={relationFocus?.id ?? null}
          onSelectEntityLink={(id) => {
            const link = (entities ? entitiesLinks : canvasEntityLinks).find((item) => item.id === id);
            if (!link) return;
            setRelationFocus({ id, pairs: link.pairs });
            dockStore.dispatch({ type: 'activate', id: 'relation' });
          }}
          entityLinks={!view.showEntityLinks ? NO_LINKS : entities ? entitiesLinks : canvasEntityLinks}
          layout={entities ? 'graph' : layout}
          blockStripes={blockStripes}
          blockNumbers={blockNumbers}
          blockFull={blockFull}
          blockUniform={blockUniform}
          onSelect={select}
          onSelectLink={selectLink}
          onSelectMany={selectMany}
          onConnect={(main || entities) && account.me && !publicView ? connectEntities : undefined}
          onMoved={(before, after) => history.moved({ canvas: layout, before, after })}
          connectMode={entities && linkTool}
          cameraKey={copy > 1 ? `${CANVAS_CAMERA_KEY[layout]}.${copy}` : CANVAS_CAMERA_KEY[layout]}
          follow={copy > 1}
          steady={entities && entitiesSteady.current}
          onProbe={entities && entityView.hover ? probeEntities : undefined}
          hoverBus={canvasHover}
          resolveFocus={resolveFocus}
          handle={copy > 1 ? copyHandle(CANVAS_WINDOW[layout], copy) : canvasHandles[layout]}
        />
        {main && (
          <BridgePanel
            items={bridgeItems}
            looking={seekingBridges}
            roots={new Set(roots.map((root) => root.address))}
            onShow={(node) => {
              const id = model.byId.has(node) ? node : node.toLowerCase();
              if (!model.byId.has(id)) {
                setNotice('This is not on the canvas now: a filter may hide it, or it is not loaded.');
                return;
              }
              select(id);
              graph.current?.centerOn(id);
            }}
            onFollow={(address) => void buildFromHere(address)}
          />
        )}
        <Button variant="ghost" icon className="absolute bottom-2 right-2 z-10" title={VIEW_PANEL_TITLE[layout]} aria-label={VIEW_PANEL_TITLE[layout]} aria-pressed={viewPanels.includes(layout)} onClick={() => toggleWindow(VIEW_PANEL_ID[layout], viewPanels.includes(layout), () => openViewPanel(layout), () => closeViewPanel(layout))}>
          <IconSettings />
        </Button>
        {entities && (
          <div className="pointer-events-none absolute left-2 top-2 right-2 z-10 flex flex-wrap items-center gap-1 text-xs text-text-secondary">
            {keepable.length > 0 && (
              <Button variant="ghost" className="pointer-events-auto h-7 px-2" onClick={keepInEntityView}>
                {keepable.every((id) => entityView.kept.includes(id)) ? 'Stop keeping' : 'Keep selected'}
                <span className="ml-1.5 text-text-muted" data-no-i18n>{hotkeyLabel('entity-keep')}</span>
              </Button>
            )}
            {keepable.length > 0 && (
              <Button variant="ghost" className="pointer-events-auto h-7 px-2" title="Keep the selected addresses and the path to them in the entity view" onClick={keepPathInEntityView}>
                Keep with path
                <span className="ml-1.5 text-text-muted" data-no-i18n>{hotkeyLabel('entity-keep-path')}</span>
              </Button>
            )}
            {entitiesModel.nodes.length === 0 && <span className="px-2">No entities among these addresses yet</span>}
          </div>
        )}
      </div>
    );
  };

  const rawMirror: Mirror = {
    shown: model,
    selectedIds,
    selectedLinkIds,
    marked: shownMarks,
    searchMatches,
    groups: rawGroups,
    removed: rawRemoved,
    hoverBus: canvasHover,
    resolveFocus,
    fadeFor,
    onSelect: select,
    onSelectLink: selectLink,
    onSelectMany: selectMany,
  };

  const viewTogglesOf = (kind: ViewKind): Toggle[] => [
    { id: 'flow', label: 'Flow animation', hint: 'Animate movement along edges', checked: views[kind].showFlow, onChange: (on) => setViewOption(kind, 'showFlow', on) },
    { id: 'transfers', label: 'Money flows', hint: 'Draw transfer edges between addresses', checked: views[kind].showTransfers, onChange: (on) => setViewOption(kind, 'showTransfers', on) },
    ...(account.config?.enabled && account.me && !publicView ? [
      { id: 'entity-colors', label: 'Color nodes by entity', hint: 'Fill every address with the colour of its entity, split evenly between several', checked: views[kind].entityColors, onChange: (on: boolean) => setViewOption(kind, 'entityColors', on) },
      { id: 'split-outlines', label: 'Split distant outlines', hint: 'Far apart addresses of one entity get separate zones of the same colour', checked: views[kind].splitOutlines, onChange: (on: boolean) => setViewOption(kind, 'splitOutlines', on) },
      { id: 'outlines', label: 'Outline entities', hint: 'Draw an outline around the addresses of every entity', checked: views[kind].outlines, disabled: collapsed && (kind === 'graph' || kind === 'timeline'), onChange: (on: boolean) => setViewOption(kind, 'outlines', on) },
      ...(kind !== 'rawgraph' ? [{ id: 'links', label: 'Entity data links', hint: 'Dashed lines between entities that are related or share identity data', checked: views[kind].showEntityLinks, onChange: (on: boolean) => setViewOption(kind, 'showEntityLinks', on) }] : []),
    ] : []),
    ...(kind === 'timeline' ? [
      { id: 'block-stripes', label: 'Block stripes', hint: 'Translucent stripes that tell neighbouring blocks apart', checked: blockStripes, onChange: setBlockStripes },
      { id: 'block-uniform', label: 'Equal block width', hint: 'Give every block the width of the widest one', checked: blockUniform, onChange: setBlockUniform },
      { id: 'block-numbers', label: 'Block numbers', hint: 'Write a faint large block number in the middle of every block', checked: blockNumbers, onChange: setBlockNumbers },
      { id: 'block-full', label: 'Full block number', hint: 'Off shows only the digits that change during the investigation', checked: blockFull, disabled: !blockNumbers, onChange: setBlockFull },
    ] : []),
  ];

  const entityToggles: Toggle[] = [
    { id: 'entity-unowned', label: 'Show addresses without entity', hint: 'Every address of the graph, not only the ones attributed to an entity', checked: entityView.unowned, onChange: (on) => entityView.set({ unowned: on }) },
    { id: 'entity-neighbors', label: 'Show neighbours of entities', hint: 'Counterparties of every entity address stay on the canvas', checked: entityView.neighbors, onChange: (on) => entityView.set({ neighbors: on }) },
    { id: 'entity-hover', label: 'Show neighbours on hover', hint: 'Counterparties appear under the pointer and leave when it moves away', checked: entityView.hover, onChange: (on) => entityView.set({ hover: on }) },
    { id: 'entity-click', label: 'Show neighbours on click', hint: 'Counterparties of a clicked address stay until the selection is cleared', checked: entityView.click, onChange: (on) => entityView.set({ click: on }) },
    { id: 'entity-relate', label: 'Drag to relate', hint: linkTool ? 'Dragging an entity onto another relates them. Turn off to move entities.' : 'Dragging moves entities. Hold Alt and drag to relate them.', checked: linkTool, onChange: (on) => entityView.set({ relate: on }) },
  ];

  const panelToggles: Toggle[] = [
    { id: 'graph-view', label: 'Graph panel', hint: 'The force-directed graph of addresses and transfers', checked: graphView, onChange: (on: boolean) => showCanvas('graph', on) },
    { id: 'timeline', label: 'Timeline panel', hint: 'A second panel with the graph laid out along block time: one row per wallet, every transaction a vertical line', checked: timeline, onChange: (on: boolean) => showCanvas('timeline', on) },
    ...(entitiesAvailable ? [{ id: 'entities-view', label: 'Entity view', hint: 'Addresses outlined by entity; other addresses can be shown or kept', checked: entitiesView, onChange: (on: boolean) => showCanvas('entities', on) }] : []),
  ];
  const changeCurrency = (currency: string) => {
    setFiatSettings({ currency });
    if (!account.me) return;
    accountApi.setCurrency(currency).then(account.setMe).catch((cause: unknown) => setNotice(errorText(cause)));
  };
  const sharedToggles: Toggle[] = [
    { id: 'swap-nodes', label: 'Swaps as nodes', hint: 'A swap that balances exactly becomes one node between the payer and the recipient, on the graph and in the entity view. Other swaps stay as they are', checked: swapNodes, onChange: toggleSwapNodes },
    { id: 'swap-merge', label: 'Merge swaps of one wallet', hint: 'Swaps a wallet made only with itself become one node with their count. Swaps that also paid someone else stay separate', checked: mergeSwaps, disabled: !swapNodes, onChange: toggleMergeSwaps },
    { id: 'auto-labels', label: 'Fetch labels automatically', hint: 'Ask the label providers in the background for addresses that join the canvas', checked: autoFetchLabels, onChange: setAutoFetchLabels },
    { id: 'taint', label: 'Show traces', hint: 'Draw traced links over the graph; turning it off hides them without losing them', checked: showTaint, onChange: setShowTaint },
    { id: 'trace-mode', label: 'Manual trace mode', hint: 'Dim everything except the marked nodes and edges', checked: traceMode, onChange: setTraceMode },
  ];

  const dockWindows: DockWindow[] = [
    ...VIEW_KINDS.map((kind): DockWindow => ({
      id: VIEW_PANEL_ID[kind],
      title: VIEW_PANEL_TITLE[kind],
      icon: <IconSettings />,
      render: () => (
        <ViewPanel
          display={kind === 'graph' || kind === 'timeline' ? { modes: displayModes, mode: displayMode, onChange: (id) => setDisplayMode(id as DisplayMode) } : undefined}
          labels={LABEL_OPTIONS}
          labelMode={views[kind].labelMode}
          onLabelModeChange={(id) => setViewOption(kind, 'labelMode', id as LabelMode)}
          toggles={viewTogglesOf(kind)}
          ownToggles={kind === 'entities' ? entityToggles : undefined}
          ownSlot={kind === 'entities' ? (
            <KeptAddresses
              kept={entityView.kept}
              onCenter={(id) => {
                setSelectedId(id);
                canvasHandles.entities.current?.centerOn(id);
              }}
              onDrop={(id) => entityView.toggleKept([id])}
            />
          ) : undefined}
          trailSlot={(
            <TrailPanel
              response={wholeResponse}
              stops={stops}
              trail={trail}
              shown={trailShown}
              dimRest={trailDims}
              selected={[...selectedIds].filter(isAddressNode)}
              onStops={changeStops}
              onShown={(on) => { changeLayoutGently(); setTrailShown(on); }}
              onDimRest={setTrailDims}
              onCenter={(id) => {
                const handle = kind === 'rawgraph' ? null : canvasHandles[kind].current;
                (handle ?? graph.current)?.centerOn(kind === 'entities' ? id : trailAlias(id));
              }}
            />
          )}
          panelToggles={panelToggles}
          sharedToggles={sharedToggles}
          fiatSlot={<FiatControls onCurrency={changeCurrency} />}
          addressForm={chainFamily() === 'tron' ? { hex: addressForm === 'hex', onChange: (hex) => setAddressForm(hex ? 'hex' : 'auto') } : undefined}
        />
      ),
      onClose: () => closeViewPanel(kind),
    })),
    {
      id: CANVAS_WINDOW.graph,
      title: 'Graph',
      icon: <IconGraph />,
      keep: true,
      canvas: true,
      render: (copy) => renderCanvas('graph', copy),
      onClose: () => showCanvas('graph', false),
    },
    {
      id: CANVAS_WINDOW.timeline,
      title: 'Timeline',
      icon: <IconLanes />,
      keep: true,
      canvas: true,
      render: (copy) => renderCanvas('timeline', copy),
      onClose: () => showCanvas('timeline', false),
    },
    {
      id: CANVAS_WINDOW.entities,
      title: 'Entity view',
      icon: <IconUsers />,
      keep: true,
      canvas: true,
      render: (copy) => (
        <div className="relative h-full min-h-0">{renderCanvas('entities', copy)}</div>
      ),
      onClose: () => showCanvas('entities', false),
    },
    ...WORKSPACE_PANELS.map((panel): DockWindow => ({
      id: panel,
      title: WORKSPACE_TITLES[panel],
      icon: WORKSPACE_ICONS[panel],
      keep: panel === 'smartimport',
      render: () => renderWorkspace(panel),
      onClose: () => closePanel(panel),
    })),
    {
      id: 'inspector',
      title: selectedIds.size > 1 ? 'Selection' : selectedLink ? 'Transfer' : 'Address',
      icon: <IconPointer />,
      render: renderInspector,
      onClose: clearSelection,
    },
    {
      id: 'monitor',
      title: 'RPC monitor',
      icon: <IconPulse />,
      render: () => <MonitorPanel monitor={monitor} chains={chains} chainId={chainId} />,
      onClose: () => setMonitorOpen(false),
    },
    {
      id: 'tasks',
      title: 'Background tasks',
      icon: <IconInbox />,
      render: () => (
        <TasksPanel
          tasks={tasks}
          chains={chains}
          monitor={monitor}
          sweep={scope === 'blocks'}
          onCancel={stopFetching}
          onSkipLabels={(chain) => { if (chain === chainId) labelFetch.skipPending(); }}
          onOpenMonitor={() => { setMonitorOpen(true); dockStore.dispatch({ type: 'activate', id: 'monitor', reveal: true }); }}
          onOpenRpc={account.me ? () => openPanel('rpc') : undefined}
        />
      ),
      onClose: () => setTasksOpen(false),
    },
    {
      id: 'labeltable',
      title: 'Label manager',
      icon: <IconTag />,
      keep: true,
      render: () => account.me && (
        <LabelTable
          me={account.me}
          chains={chains}
          chainId={chainId}
          onFocusAddress={(address) => {
            const id = address.toLowerCase();
            if (model.byId.has(id)) {
              setSelectedId(id);
              graph.current?.centerOn(id);
            } else {
              setNotice('This address is not on the current graph.');
            }
          }}
          onChanged={(addresses, chain) => {
            if (chain === chainId) void refreshUserLabels(addresses, chain).catch(() => undefined);
          }}
        />
      ),
      onClose: () => setLabelTableOpen(false),
    },
    {
      id: 'transactions',
      title: 'Transactions',
      icon: <IconRows />,
      render: () => (
        <RawPanel
          chainId={chainId}
          curator={account.me?.registry_curator ?? false}
          focus={rawFocus}
          onFocus={(tx) => (tx ? openRawTx(tx) : setRawFocus(null))}
          scope={txScope}
          onScopeClear={() => { setSheetScope(null); setSheetLinkScope(null); }}
          graphHashes={graphHashes}
          graphBlocks={graphBlocks}
          groups={groups}
          onHideTxs={hideTxs}
          onGroupTxs={(target, hashes) => groupItems(target, [], hashes)}
        />
      ),
      onClose: () => setSheetOpen(false),
    },
    {
      id: 'rawgraph',
      title: 'Raw graph',
      icon: <IconGraph />,
      keep: true,
      render: (copy) => (
        <div className="h-full" onPointerDownCapture={() => setActiveView('rawgraph')}>
        <RawGraphPanel
          chainId={chainId}
          palette={palette}
          labelMode={views.rawgraph.labelMode}
          showFlow={views.rawgraph.showFlow}
          showTransfers={views.rawgraph.showTransfers}
          nodeColors={views.rawgraph.entityColors ? entityNodeColors : null}
          splitOutlines={views.rawgraph.splitOutlines}
          hashes={txScope?.hashes ?? graphHashes}
          scopeLabel={txScope?.label ?? null}
          decoded={rawModel}
          nodeLabels={nodeLabels}
          onOpenTx={openRawTx}
          onSettings={() => toggleWindow(VIEW_PANEL_ID.rawgraph, viewPanels.includes('rawgraph'), () => openViewPanel('rawgraph'), () => closeViewPanel('rawgraph'))}
          mirror={rawMirror}
          details={rawDetails && copy === 1}
          onInspect={inspectRaw}
          onModel={copy > 1 ? ignoreRawModel : setRawKnown}
          onCenter={(id) => graph.current?.centerOn(id)}
          handle={copy > 1 ? copyHandle('rawgraph', copy) : rawGraphCanvas}
          detailsHosts={rawNodeHosts}
          cameraKey={copy > 1 ? `ledgerscope.rawgraph.camera.${copy}` : undefined}
          chain={chain}
        />
        </div>
      ),
      onClose: () => setRawGraphOpen(false),
    },
    {
      id: 'rawnode',
      title: selectedIds.size === 0 && selectedLinkIds.size > 0 ? 'Raw transfer' : 'Raw node',
      icon: <IconPointer />,
      render: () => <DetailsHost onHosts={setRawNodeHosts} />,
      onClose: () => setRawDetails(false),
    },
    {
      id: 'relation',
      title: 'Entity relation',
      icon: <IconUsers />,
      render: () => account.me && relationFocus && (
        <div className="h-full overflow-y-auto overscroll-contain">
          <RelationPanel key={relationFocus.id} me={account.me} relations={focusedRelations} onOpen={openEntity} onChanged={registryChanged} />
        </div>
      ),
      onClose: () => setRelationFocus(null),
    },
    {
      id: 'rawtx',
      title: 'Raw transaction',
      icon: <IconRows />,
      render: () => rawFocus && chainId !== null && (
        <div className="h-full overflow-y-auto overscroll-contain">
          <RawTxDetails chainId={rawFocus.chain_id ?? chainId} txHash={rawFocus.tx_hash} block={rawFocus.block_number} chain={rawFocus.chain_id === undefined ? chain : chains.find((item) => item.chain_id === rawFocus.chain_id) ?? null} />
        </div>
      ),
      onClose: () => setRawFocus(null),
    },
  ];

  const keepable = [...new Set([...selectedIds, ...(selectedId ? [selectedId] : [])])]
    .filter((id) => isAddressNode(id) && !graphEntities.owner.has(id) && shownAddressModel.byId.has(id));
  const keepablePath = () => {
    const ids = new Set<string>();
    for (const id of keepable) {
      const path = entityView.route[entityView.route.length - 1] === id ? entityView.route : routeTo(shownAddressModel, id, graphEntities.owner.keys()) ?? [id];
      for (const step of path) if (!graphEntities.owner.has(step) && shownAddressModel.byId.has(step)) ids.add(step);
    }
    return [...ids];
  };
  const keepPathInEntityView = () => {
    const ids = keepablePath();
    const removing = ids.every((id) => entityView.kept.includes(id));
    entityView.toggleKept(ids);
    setNotice(removing ? 'Path removed from the entity view' : 'Path kept in the entity view');
  };
  const keepInEntityView = () => {
    const removing = keepable.every((id) => entityView.kept.includes(id));
    entityView.toggleKept(keepable);
    setNotice(removing ? 'Removed from the entity view' : 'Kept in the entity view');
  };

  const togglePanelHotkey = (id: WorkspacePanel) => () => toggleWindow(id, openPanels.includes(id), () => openPanel(id), () => closePanel(id));
  const cycleLabels = () => setLabelMode(labelCycle[labelMode]);
  const accountHotkey = (action: AccountAction, enabled = true) => (accountOn && account.me && enabled ? () => accountAction(action) : undefined);
  const canTravel = !caseScreen && !dialog && !reportMode && !shareTarget;
  const candidates: Array<[HotkeyId, (() => void) | undefined]> = [
    ['undo', canTravel ? undo : undefined],
    ['redo', canTravel ? redo : undefined],
    ['zoom-in', hasGraph ? () => graph.current?.zoomBy(1.35) : undefined],
    ['zoom-out', hasGraph ? () => graph.current?.zoomBy(1 / 1.35) : undefined],
    ['unpin', hasGraph ? () => graph.current?.unpinAll() : undefined],
    ['mark-selection', hasGraph && (selectedIds.size > 0 || selectedLinkIds.size > 0) ? toggleMark : undefined],
    ['flow', hasGraph ? () => setShowFlow(!showFlow) : undefined],
    ['entity-keep-path', entitiesAvailable && keepable.length > 0 ? keepPathInEntityView : undefined],
    ['entity-keep', entitiesAvailable && keepable.length > 0 ? keepInEntityView : undefined],
    ['labels', hasGraph ? cycleLabels : undefined],
    ['theme', () => setTheme(theme === 'dark' ? 'light' : 'dark')],
    ['panels-toggle', () => dockStore.dispatch({ type: 'toggleAll', ids: openWindows.filter((id) => !CANVAS_KINDS.some((kind) => CANVAS_WINDOW[kind] === id)) })],
    ['panel-addresses', togglePanelHotkey('addresses')],
    ['panel-advanced', togglePanelHotkey('advanced')],
    ['panel-timeline', togglePanelHotkey('timeline')],
    ['panel-filters', togglePanelHotkey('filters')],
    ['panel-groups', togglePanelHotkey('groups')],
    ['panel-focus', togglePanelHotkey('focus')],
    ['panel-legend', togglePanelHotkey('legend')],
    ['panel-stats', togglePanelHotkey('stats')],
    ['panel-tls', togglePanelHotkey('tls')],
    ['panel-draw', togglePanelHotkey('draw')],
    ['panel-display', () => toggleWindow(VIEW_PANEL_ID[activeView], viewPanels.includes(activeView), () => openViewPanel(activeView), () => closeViewPanel(activeView))],
    ['monitor', () => toggleWindow('monitor', monitorOpen, () => setMonitorOpen(true), () => setMonitorOpen(false))],
    ['transactions', () => {
      setSheetScope(null);
      setSheetLinkScope(null);
      setSheetOpen(!sheetOpen);
    }],
    ['export-png', hasGraph ? () => graph.current?.exportPng('ledgerscope.png') : undefined],
    ['export-json', hasGraph ? exportJson : undefined],
    ['snapshot', editable && canvas && saveState !== 'saving' && accountOn ? () => setDialog('snapshot') : undefined],
    ['canvases', accountOn && account.me ? () => setDialog('canvases') : undefined],
    ['case', accountHotkey('case')],
    ['entities', accountHotkey('entities')],
    ['claims', accountHotkey('claims')],
    ['registry', accountHotkey('registry')],
    ['case-screen', accountOn && account.me && !publicView ? () => setCaseScreen((open) => !open) : undefined],
    ['labels-mine', accountHotkey('labels')],
    ['teams', accountHotkey('teams')],
    ['rpc', accountHotkey('rpc', !!account.config?.personal_rpc)],
    ['tls-deanon', accountHotkey('tls')],
  ];
  hotkeyActions.current = Object.fromEntries(candidates.filter((entry): entry is [HotkeyId, () => void] => entry[1] !== undefined));

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <TopBar
        allNetworks={allNetworks}
        onAllNetworks={showNetworks}
        chains={chains}
        chain={chain}
        defaultChain={defaultChain}
        onChainChange={changeChain}
        onChainsRefresh={() => void refreshChains()}
        menuSlot={<RailMenu groups={railGroups} />}
        loading={loading || buildingFromId !== null}
        theme={theme}
        onThemeChange={setTheme}
        accountSlot={account.config?.enabled ? (
          <AccountMenu me={account.me} onSignIn={() => setDialog('auth')} onAction={accountAction} />
        ) : null}
      />

      <DockArea
        store={dockStore}
        windows={dockWindows}
        open={openWindows}
        className="relative min-h-0 flex-1 overflow-hidden bg-plane"
      >
        {reportMode && (
          <ReportDialog
            mode={reportMode}
            canvasId={account.me && !publicView ? canvas?.id ?? null : null}
            caseData={canvas?.case_id && openCase.data?.info.id === canvas.case_id ? openCase.data : null}
            model={plainAddressModel}
            chain={chain}
            span={selection}
            canvasTitle={canvas?.title ?? null}
            selected={[...selectedIds]}
            entities={publicView ? [] : graphEntities.data?.entities ?? []}
            owner={publicView ? new Map() : graphEntities.owner}
            groups={groups}
            links={publicView ? [] : graphEntities.data?.links ?? []}
            risk={(taintLayer ?? response)?.taint?.risk ?? null}
            author={account.me?.user.name ?? ''}
            snapshot={(addresses, entities) => graph.current?.snapshot((id) => addresses.has(id) || (isSwapNode(id) && [...(model.neighbors.get(id) ?? [])].some((near) => addresses.has(near) || entities.has(entityIdOf(near) ?? ''))) || (isEntityNode(id) && entities.has(entityIdOf(id) ?? ''))) ?? null}
            onClose={() => setReportMode(null)}
          />
        )}

        {relating && account.me && (
          <Modal title="New relation" subtitle={`${relating.from.name} → ${relating.to.name}`} onClose={() => setRelating(null)}>
            <RelateEntities
              me={account.me}
              entities={[relating.from, relating.to]}
              startOpen
              onDone={(text) => { setRelating(null); setNotice(text); }}
              onCancel={() => setRelating(null)}
            />
          </Modal>
        )}

        {(displayMode !== 'addresses' || !showTransfers) && (
          <Panel
            className="absolute bottom-[calc(var(--sheet-h)+8px)] left-1/2 z-10 flex -translate-x-1/2 items-center gap-1 p-1 text-xs text-text-secondary"
            role="status"
          >
            {displayMode !== 'addresses' && (
              <Button variant="ghost" className="h-7 px-2" title="Back to addresses" onClick={() => setDisplayMode('addresses')}>
                {DISPLAY_TITLE[displayMode]} view ×
              </Button>
            )}
            {!showTransfers && (
              <Button variant="ghost" className="h-7 px-2" onClick={() => setShowTransfers(true)}>Transfers hidden ×</Button>
            )}
          </Panel>
        )}

        <div
          className="pointer-events-none absolute inset-0 bg-[radial-gradient(120%_90%_at_50%_40%,transparent_55%,color-mix(in_srgb,var(--plane)_70%,transparent)_100%)]"
          aria-hidden="true"
        />

        {filterActivity.hasActiveFilters && !openPanels.includes('filters') && (
          <Panel
            className="absolute left-[calc(var(--investigation-w)+12px)] top-1.5 z-10 flex items-center gap-1 p-1 text-xs text-text-secondary transition-[left] duration-150"
            role="status"
            aria-label={`${filterActivity.activeFilterCount} active ${filterActivity.activeFilterCount === 1 ? 'filter' : 'filters'}`}
          >
            <Button variant="ghost" className="h-7 px-2" onClick={() => openPanel('filters')}>
              <IconFilter size={13} /> {filterActivity.summary}
            </Button>
            <span className="h-4 w-px bg-hairline" aria-hidden="true" />
            <Button variant="ghost" className="h-7 px-2" onClick={resetFilters}>Reset</Button>
          </Panel>
        )}

        {pending && (
          <RpcConfirm
            confirmation={pending}
            onConfirm={() => {
              const waiting = waitingTrace.current;
              if (waiting) {
                if (askingChain.current !== null) tracedChains.current.add(askingChain.current);
                void runTrace(waiting.seeds, waiting.settings, true);
                return;
              }
              void run(true).then((payload) => {
                void refreshCoverage();
                finishImport(payload);
              });
            }}
            onCancel={() => {
              waitingTrace.current = null;
              importFollowUp.current = null;
              setPending(null);
            }}
          />
        )}

        {!loading && !pending && error && (
          <div className="pointer-events-none absolute bottom-[var(--sheet-h)] left-[var(--investigation-w)] right-[var(--inspector-w)] top-0 z-11 grid place-content-center p-6 text-center">
            <Panel className="pointer-events-auto grid max-w-[440px] justify-items-center gap-2 px-6 py-[22px]">
              <h2 className="m-0 text-base font-semibold text-critical">Could not load the graph</h2>
              <p className="m-0 text-[13px] text-text-secondary">{error}</p>
              <Button variant="primary" onClick={() => void run()}>Retry</Button>
            </Panel>
          </div>
        )}

        {shortcutsOpen && <ShortcutsHelp onClose={() => setShortcutsOpen(false)} />}
        {paletteOpen && <CommandPalette commands={paletteCommands} onClose={() => setPaletteOpen(false)} />}

        {hasGraph && canvasSearchOpen && (
          <CanvasSearch
            query={search}
            hits={searchHits}
            onQueryChange={setSearch}
            onPick={(id) => {
              select(id);
              graph.current?.centerOn(id);
              revealInEntities(id);
            }}
            onClose={() => setCanvasSearchOpen(false)}
          />
        )}

        {account.me && <RpcDiscoveryIndicator chains={chains} onOpen={() => openPanel('rpc')} />}

        {notice && (
          <Panel className="absolute bottom-[calc(var(--sheet-h)+108px)] left-1/2 z-40 flex max-w-[560px] -translate-x-1/2 items-center gap-3 px-4 py-2.5 text-xs text-text-secondary shadow-pop" role="status">
            <span>{notice}</span>
            <Button variant="ghost" className="h-7 px-2" onClick={() => setNotice(null)}>Dismiss</Button>
          </Panel>
        )}
      </DockArea>

      {caseScreen && account.me && !publicView && (
        <CaseScreen
          me={account.me}
          current={openCase}
          canvas={canvas}
          chains={chains}
          onOpenCanvas={(id, focus) => void openCaseCanvas(id, focus).then((opened) => opened && setCaseScreen(false))}
          onPlaced={placeCanvas}
          onHandedOver={handedOver}
          notice={notice}
          onClose={() => setCaseScreen(false)}
        />
      )}
      {dialog === 'auth' && account.config && (
        <AuthDialog registrationOpen={account.config.registration_open} onSignedIn={signedIn} onClose={() => setDialog(null)} />
      )}
      {dialog === 'profile' && account.me && (
        <ProfileDialog me={account.me} onChanged={account.setMe} onSignedOutEverywhere={signedOut} onClose={() => setDialog(null)} />
      )}
      {dialog === 'teams' && account.me && (
        <TeamsDialog me={account.me} onTeamsChanged={account.refresh} onClose={() => setDialog(null)} />
      )}
      {dialog === 'canvases' && account.me && (
        <CanvasesDialog
          me={account.me}
          chains={chains}
          currentId={canvas?.id ?? null}
          onOpen={(picked, at) => {
            void leaveCanvas().then((left) => left && openCanvas(picked.id, at));
          }}
          onChanged={(changed) => {
            if (canvas?.id === changed.id) setCanvas(changed);
          }}
          onShare={(picked) => {
            setShareTarget(picked);
            setDialog('share');
          }}
          onDeleted={(id) => {
            if (canvas?.id === id) detachCanvas();
            void openCase.reload();
          }}
          onSaveNew={() => {
            setSaveError(null);
            setDialog('save');
          }}
          onDetach={canvas ? () => {
            detachCanvas();
            setDialog(null);
          } : undefined}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'save' && account.me && (
        <SaveCanvasDialog
          me={account.me}
          initialTitle={canvas ? `${canvas.title} (copy)` : roots[0] ? `Investigation ${roots[0].address.slice(0, 10)}` : 'Investigation'}
          busy={saving}
          error={saveError}
          onSave={(title, owner) => void saveNew(title, owner)}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'snapshot' && canvas && (
        <SnapshotDialog
          canvasTitle={canvas.title}
          busy={saving}
          error={saveError}
          onSave={(label) => void save(label)}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'share' && shareTarget && (
        <ShareDialog canvas={shareTarget} onClose={() => setDialog(null)} />
      )}
      {dialog === 'labels' && account.me && (
        <LabelsDialog
          me={account.me}
          chains={chains}
          chainId={chainId}
          onFocusAddress={(address) => {
            const id = address.toLowerCase();
            if (model.byId.has(id)) {
              setDialog(null);
              setSelectedId(id);
              graph.current?.centerOn(id);
            } else {
              setNotice('This address is not on the current graph.');
            }
          }}
          onChanged={(address) => void refreshUserLabels([address]).catch(() => undefined)}
          onClose={() => setDialog(null)}
        />
      )}
      {traceSeeds && traceSeeds.length > 0 && (
        <TraceDialog
          seeds={traceSeeds}
          initial={traceSettings}
          maxDepth={limits.maxDepth}
          busy={tracing}
          signedIn={!!account.me && !publicView}
          onTrace={(settings) => void runTrace(traceSeeds, settings)}
          onClose={() => setTraceSeeds(null)}
        />
      )}
      {dialog === 'registry' && account.me && (
        <RegistrySettingsDialog me={account.me} onClose={() => setDialog(null)} />
      )}
      {dialog === 'exchange' && account.me && (
        <ExchangeDialog
          me={account.me}
          chains={chains}
          onLabelsChanged={(addresses) => void refreshUserLabels(addresses).catch(() => undefined)}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'info' && account.me && (
        <InfoDialog
          chains={chains}
          chainId={chainId}
          curator={account.me.registry_curator ?? false}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'tls' && account.me && (
        <TlsDeanonDialog
          chains={chains}
          chainId={chainId}
          canvasRange={hasGraph ? { from: Math.min(...ranges.map((range) => range.from)), to: Math.max(...ranges.map((range) => range.to)) } : undefined}
          onChange={() => void tlsLinks.refresh()}
          onClose={() => setDialog(null)}
        />
      )}
    </div>
  );
}
