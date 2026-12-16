import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';

import { ApiError, RpcConfirmationRequired, canvasContext, fetchChains, fetchCoverage, fetchGraph, fetchHead, fetchHistogram, fetchTaint, setCanvasContext } from './api/client';
import { canvasApi, isUserLabelSource, labelApi, type SourcedLabel, type CanvasInfo, type CanvasVersion, type Me, type OwnerRequest, type UserLabel } from './api/account';
import type {
  AddressLabel,
  ChainInfo,
  CoverageResponse,
  GraphResponse,
  GraphRoot,
  GraphScope,
  HistogramResponse,
  RpcConfirmation,
  TraceSettings,
} from './api/types';
import { TraceDialog } from './components/TraceDialog';
import { SmartImportPanel } from './components/SmartImportPanel';
import { EntitiesPanel, InterplayPanel } from './components/EntityPanels';
import { mergeGraphs, mergeTraces, withoutTaint } from './lib/mergeGraph';
import { readTrace, writeTrace } from './lib/traceSettings';
import { useGraphEntities } from './lib/useGraphEntities';
import { collapseByEntity, entityIdOf, entityNodeId, isEntityNode } from './graph/entityView';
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
import { TxSheet } from './components/TxSheet';
import { useAddressForm } from './lib/useAddressForm';
import { readCanvasState, writeCanvasState } from './lib/persist';
import { findHotkey, hotkeyLabel, type HotkeyId } from './lib/hotkeys';
import { WORKSPACE_PANELS, WORKSPACE_TITLES, WorkspacePanelBody, type WorkspacePanel } from './components/SidePanel';
import { BlockRangePanel } from './components/BlockRangePanel';
import { Timeline, type BlockBounds } from './components/Timeline';
import { AddressForm } from './components/AddressForm';
import { IndexedStrip } from './components/IndexedStrip';
import { TopBar } from './components/TopBar';
import { getFilterActivity } from './components/filterActivity';
import { RpcConfirm } from './components/RpcConfirm';
import { CommandPalette, type Command } from './components/CommandPalette';
import { DisplayPanel } from './components/DisplayPanel';
import { readViewSettings, writeViewSettings } from './lib/viewSettings';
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
import { LabelFetchIndicator } from './components/LabelFetchIndicator';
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
import { registryApi, type AddressInfo, type EntityRef, type GraphEntity } from './api/registry';
import { RelateEntities } from './components/multi/EntitySummary';
import { ReportDialog, type ReportMode } from './components/ReportDialog';
import { Modal, errorText } from './components/Modal';
import { MonitorPanel } from './components/monitor/MonitorPanel';
import { BuildProgress } from './components/monitor/BuildProgress';
import { ScanProgress } from './components/monitor/ScanProgress';
import { Button, Panel, cx } from './components/ui';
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
import { chainFamily, parseAddressInput, readStoredChain, setActiveChain, setAddressForm, storeChain } from './lib/chain';
import {
  documentBytes,
  fingerprint,
  parseDocument,
  restoredPositions,
  toDocument,
  type CanvasDocument,
  type CanvasState,
} from './lib/canvasDocument';
import { clearSession, readLastCanvas, readSession, writeLastCanvas, writeSession } from './lib/session';
import { applySelection, component, grow, invert, neighborsOnly, shrink, type SelectMode } from './lib/selection';
import { useAccount } from './lib/useAccount';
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

const INITIAL_SELECTION: BlockBounds = { from: 21_000_000, to: 21_000_010 };
const FALLBACK_LIMITS = { maxDepth: 5, maxRoots: 64, maxBlocks: Number.POSITIVE_INFINITY };
const HEAD_WINDOW = 100;
const ANNOTATIONS_KEY = 'ledgerscope:annotations:v1';
function readAnnotations(): Annotation[] {
  try { const stored = localStorage.getItem(ANNOTATIONS_KEY); return stored ? JSON.parse(stored) as Annotation[] : []; } catch { return []; }
}

const WORKSPACE_ICONS: Record<WorkspacePanel, React.ReactNode> = {
  display: <IconEye />,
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
  registry: <IconBuilding />,
  claims: <IconInbox />,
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
const canvasHover = createHoverBus();
const ignoreAnnotations = () => undefined;

const DOCK_DEFAULTS: DockLayout = {
  groups: [
    { id: 'canvas-graph', tabs: ['canvas-graph'], active: 'canvas-graph', mode: 'docked', edge: 'center', col: 0, width: 640, height: 420, share: 1.6, span: 1, rect: { x: 120, y: 48, w: 760, h: 520 }, z: 5 },
    { id: 'canvas-timeline', tabs: ['canvas-timeline'], active: 'canvas-timeline', mode: 'docked', edge: 'center', col: 0, width: 640, height: 320, share: 1, span: 1, rect: { x: 160, y: 120, w: 820, h: 380 }, z: 6 },
    { id: 'canvas-entities', tabs: ['canvas-entities'], active: 'canvas-entities', mode: 'docked', edge: 'center', col: 0, width: 640, height: 360, share: 1, span: 1, rect: { x: 200, y: 160, w: 760, h: 460 }, z: 7 },
    { id: 'workspace', tabs: [...WORKSPACE_PANELS], active: 'addresses', mode: 'floating', edge: 'left', col: 0, width: 300, height: 240, share: 1, span: 1, rect: { x: 8, y: 6, w: 300, h: 640 }, z: 1 },
    { id: 'inspector', tabs: ['inspector'], active: 'inspector', mode: 'docked', edge: 'right', col: 0, width: 264, height: 280, share: 1, span: 1, rect: { x: 100_000, y: 8, w: 300, h: 600 }, z: 2 },
    { id: 'monitor', tabs: ['monitor'], active: 'monitor', mode: 'docked', edge: 'bottom', col: 0, width: 420, height: 220, share: 1, span: 1, rect: { x: 100_000, y: 8, w: 520, h: 640 }, z: 3 },
    { id: 'transactions', tabs: ['transactions'], active: 'transactions', mode: 'docked', edge: 'bottom', col: 0, width: 420, height: 220, share: 1, span: 1, rect: { x: 100_000, y: 100_000, w: 820, h: 320 }, z: 4 },
  ],
  pinned: ['transactions'],
  collapsed: [],
};

const dockStore = createDockStore(DOCK_DEFAULTS, 'ledgerscope:dock:v2');
const OUTLINES_KEY = 'ledgerscope:entity-outlines:v1';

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

function readMonitorOpen(): boolean {
  try {
    return localStorage.getItem(MONITOR_OPEN_KEY) === '1';
  } catch {
    return false;
  }
}
const selectPinned = (layout: DockLayout) => layout.pinned;
type Dialog = 'auth' | 'profile' | 'teams' | 'canvases' | 'labels' | 'rpc' | 'tls' | 'info' | 'save' | 'snapshot' | 'share' | 'registry';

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

const LABEL_ORDER: Record<UserLabel['owner']['kind'], number> = { canvas: 0, user: 1, team: 2, global: 3 };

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

export default function App() {
  const [theme, setTheme] = useTheme();
  const [palette, setPalette] = useState<VizPalette>(() => readPalette());
  const [roots, setRoots] = useState<GraphRoot[]>([]);
  const [scope, setScope] = useState<GraphScope>('roots');
  const [ranges, setRanges] = useState<BlockSpan[]>([INITIAL_SELECTION]);
  const [activeRange, setActiveRange] = useState(0);
  const selection = ranges[activeRange] ?? ranges[0] ?? INITIAL_SELECTION;
  const [chains, setChains] = useState<ChainInfo[]>([]);
  const [chainId, setChainId] = useState<number | null>(null);
  const [defaultChain, setDefaultChain] = useState<number | null>(null);
  const [chainsLoaded, setChainsLoaded] = useState(false);

  const [response, setResponse] = useState<GraphResponse | null>(null);
  const [taintLayer, setTaintLayer] = useState<GraphResponse | null>(null);
  const [traceSeeds, setTraceSeeds] = useState<string[] | null>(null);
  const updateGraphs = useCallback((update: (graph: GraphResponse) => GraphResponse) => {
    setResponse((current) => (current ? update(current) : current));
    setTaintLayer((current) => (current ? update(current) : current));
  }, []);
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
  const initialView = useMemo(readViewSettings, []);
  const [traceMode, setTraceMode] = useState(persisted.traceMode);
  const hasMarks = marked.nodes.size > 0 || marked.links.size > 0;
  const [removedNodeIds, setRemovedNodeIds] = useState<Set<string>>(() => new Set());
  const [hiddenTxs, setHiddenTxs] = useState<Set<string>>(() => new Set());
  const [groups, setGroups] = useState<GraphGroup[]>([]);
  const [focus, setFocus] = useState<FocusSettings>(readFocus);
  const [dimmed, setDimmed] = useState<Set<string>>(() => new Set());
  const [annotations, setAnnotations] = useState<Annotation[]>(readAnnotations);
  const [annotationTool, setAnnotationTool] = useState<AnnotationTool>('select');
  const [annotationStyle, setAnnotationStyle] = useState<AnnotationStyle>(DEFAULT_ANNOTATION_STYLE);
  const [labelMode, setLabelMode] = useState<LabelMode>(initialView.labelMode);
  const [showFlow, setShowFlow] = useState(initialView.showFlow);
  const [showTransfers, setShowTransfers] = useState(initialView.showTransfers);
  const [showTaint, setShowTaint] = useState(initialView.showTaint);
  const [autoFetchLabels, setAutoFetchLabels] = useState(initialView.autoFetchLabels);
  const [showEntityLinks, setShowEntityLinks] = useState(initialView.showEntityLinks);
  const [initialOutlines] = useState(readOutlines);
  const [showEntityOutlines, setShowEntityOutlines] = useState(initialOutlines.all);
  const [outlinedEntityIds, setOutlinedEntityIds] = useState<Set<string>>(initialOutlines.ids);
  useEffect(() => {
    try {
      localStorage.setItem(OUTLINES_KEY, JSON.stringify({ all: showEntityOutlines, ids: [...outlinedEntityIds] }));
    } catch {
      return;
    }
  }, [showEntityOutlines, outlinedEntityIds]);
  const [hiddenEntityIds, setHiddenEntityIds] = useState<Set<string>>(() => new Set());
  const [displayMode, setDisplayMode] = useState<DisplayMode>(initialView.displayMode);
  const [timeline, setTimeline] = useState(initialView.timeline);
  const [entitiesView, setEntitiesView] = useState(initialView.entitiesView);
  const [graphView, setGraphView] = useState(initialView.graphView);
  const [blockStripes, setBlockStripes] = useState(initialView.blockStripes);
  const [blockNumbers, setBlockNumbers] = useState(initialView.blockNumbers);
  const [blockFull, setBlockFull] = useState(initialView.blockFull);
  const [blockUniform, setBlockUniform] = useState(initialView.blockUniform);
  useEffect(() => {
    writeViewSettings({ displayMode, timeline, entitiesView, graphView, blockStripes, blockNumbers, blockFull, blockUniform, labelMode, showFlow, showTransfers, showTaint, autoFetchLabels, showEntityLinks });
  }, [displayMode, timeline, entitiesView, graphView, blockStripes, blockNumbers, blockFull, blockUniform, labelMode, showFlow, showTransfers, showTaint, autoFetchLabels, showEntityLinks]);
  const collapsed = displayMode === 'entities';
  const [linkTool, setLinkTool] = useState(true);
  const [relating, setRelating] = useState<{ from: EntityRef; to: EntityRef } | null>(null);
  const [reportMode, setReportMode] = useState<ReportMode | null>(null);
  const [frozen, setFrozen] = useState(false);
  const [openPanels, setOpenPanels] = useState<WorkspacePanel[]>(readOpenPanels);
  const openPanelsRef = useRef(openPanels);
  openPanelsRef.current = openPanels;
  const [monitorOpen, setMonitorOpen] = useState(readMonitorOpen);
  useEffect(() => {
    try {
      localStorage.setItem(OPEN_PANELS_KEY, JSON.stringify(openPanels));
      localStorage.setItem(MONITOR_OPEN_KEY, monitorOpen ? '1' : '0');
    } catch {
      return;
    }
  }, [openPanels, monitorOpen]);
  const pinned = useDockStore(dockStore, selectPinned);
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;
  const [inspectorKept, setInspectorKept] = useState(false);
  const hotkeyActions = useRef<Partial<Record<HotkeyId, () => void>>>({});
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target?.isContentEditable;
      if (typing || event.defaultPrevented || event.repeat) return;
      const actions = hotkeyActions.current;
      const id = findHotkey(event, Object.keys(actions) as HotkeyId[]);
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
    dockStore.dispatch({ type: 'activate', id });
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
  const contextCanvas = publicView ? null : canvas?.id ?? null;
  const contextWritable = canvas !== null && canvas.access !== 'view';
  useEffect(() => {
    const moved = canvasContext() !== contextCanvas;
    setCanvasContext(contextCanvas, contextWritable);
    if (moved) registryChanged();
  }, [contextCanvas, contextWritable]);
  const [notice, setNotice] = useState<string | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [scanHidden, setScanHidden] = useState(false);
  const [canvasSearchOpen, setCanvasSearchOpen] = useState(false);
  const [sheetOpen, setSheetOpen] = useState(false);
  const [sheetScope, setSheetScope] = useState<string | null>(null);
  const [sheetLinkScope, setSheetLinkScope] = useState<string | null>(null);
  const addressForm = useAddressForm();
  const loadStartedAt = useRef(0);

  const graphCanvas = useRef<GraphHandle | null>(null);
  const timelineCanvas = useRef<GraphHandle | null>(null);
  const entitiesCanvas = useRef<GraphHandle | null>(null);
  const canvasHandles: Record<CanvasKind, { current: GraphHandle | null }> = { graph: graphCanvas, timeline: timelineCanvas, entities: entitiesCanvas };
  const focusedCanvas = useRef<CanvasKind>('graph');
  const openWindowsRef = useRef<string[]>([]);
  const graph = useMemo(() => {
    const handleOf = (layout: CanvasKind) => canvasHandles[layout].current;
    const shown = (layout: CanvasKind) => isShown(dockStore.getState(), new Set(openWindowsRef.current), CANVAS_WINDOW[layout]);
    const order = (): CanvasKind[] => [focusedCanvas.current, ...CANVAS_KINDS.filter((layout) => layout !== focusedCanvas.current)];
    const primary = () => {
      const layouts = order();
      const visible = layouts.find((layout) => shown(layout) && handleOf(layout));
      return visible ? handleOf(visible) : layouts.map(handleOf).find((handle) => handle) ?? null;
    };
    const current: GraphHandle = {
      fit: () => primary()?.fit(),
      zoomBy: (factor) => primary()?.zoomBy(factor),
      centerOn: (id) => {
        for (const layout of CANVAS_KINDS) if (shown(layout)) handleOf(layout)?.centerOn(id);
      },
      reheat: () => {
        graphCanvas.current?.reheat();
        entitiesCanvas.current?.reheat();
      },
      unpinAll: () => {
        for (const layout of CANVAS_KINDS) handleOf(layout)?.unpinAll();
      },
      exportPng: (filename) => primary()?.exportPng(filename),
      snapshot: (keep) => (graphCanvas.current ?? timelineCanvas.current)?.snapshot(keep) ?? null,
    };
    return { current };
  }, []);
  const annotationUndo = useRef<Annotation[][]>([]);
  const annotationRedo = useRef<Annotation[][]>([]);
  const annotationsRef = useRef(annotations);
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
  useEffect(() => { annotationsRef.current = annotations; }, [annotations]);

  const changeAnnotations = useCallback((next: Annotation[]) => {
    annotationUndo.current.push(annotationsRef.current);
    if (annotationUndo.current.length > 100) annotationUndo.current.shift();
    annotationRedo.current = [];
    annotationsRef.current = next;
    setAnnotations(next);
  }, []);

  const deferredFilters = useDeferredValue(filterState);
  const filters = useMemo<GraphFilters>(() => ({ ...deferredFilters, focus: '' }), [deferredFilters]);
  const hidden = useMemo(() => hiddenSets(removedNodeIds, hiddenTxs, groups), [groups, hiddenTxs, removedNodeIds]);
  const shownResponse = useMemo(
    () => (showTaint ? mergeGraphs(response, taintLayer) : response ? withoutTaint(response) : null),
    [response, showTaint, taintLayer],
  );
  const visibleResponse = useMemo(() => (shownResponse ? withoutTxs(shownResponse, hidden.txs) : null), [hidden.txs, shownResponse]);
  const rawModel = useMemo(() => {
    if (!visibleResponse) return EMPTY_MODEL;
    const previous = restored.current ?? (modelRef.current.nodes.length > 0 ? positionsOf(modelRef.current) : undefined);
    return buildGraph(visibleResponse, filters, previous);
  }, [visibleResponse, filters]);

  useEffect(() => {
    if (rawModel.nodes.length > 0 && (response || roots.length === 0)) restored.current = null;
  }, [rawModel, response, roots.length]);
  const addressModel = useMemo(() => withoutNodes(rawModel, hidden.nodes), [rawModel, hidden.nodes]);
  const entityAddresses = useMemo(() => addressModel.nodes.map((node) => node.id), [addressModel]);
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
  const shownAddressModel = useMemo(
    () => (entityHiddenNodes.size > 0 ? withoutNodes(addressModel, entityHiddenNodes) : addressModel),
    [addressModel, entityHiddenNodes],
  );
  const model = useMemo(
    () => (collapsed ? collapseByEntity(shownAddressModel, graphEntities.owner) : shownAddressModel),
    [shownAddressModel, collapsed, graphEntities.owner],
  );
  const entitiesAvailable = !!account.me && !publicView && !!account.config?.enabled;
  const entitiesShown = entitiesView && entitiesAvailable;
  const entitiesNodes = useRef<ReadonlyMap<string, GraphModel['nodes'][number]>>(new Map());
  const entitiesModel = useMemo(() => {
    if (!entitiesShown) return EMPTY_MODEL;
    const next = detachedModel(collapseByEntity(shownAddressModel, graphEntities.owner, true), entitiesNodes.current);
    entitiesNodes.current = next.byId;
    return next;
  }, [entitiesShown, shownAddressModel, graphEntities.owner]);
  const resolveFocus = useCallback((id: string): readonly string[] => {
    const entityId = entityIdOf(id);
    if (entityId) return entityMembers.get(entityId) ?? [];
    const owner = graphEntities.owner.get(id);
    return owner ? [entityNodeId(owner.id)] : [];
  }, [entityMembers, graphEntities.owner]);
  const entitiesInfo = useMemo(() => {
    const map = new Map<string, GraphEntity[]>();
    for (const graph of graphEntities.data?.entities ?? []) map.set(entityNodeId(graph.entity.id), [graph]);
    return map;
  }, [graphEntities.data]);
  const timelineNodes = useRef<ReadonlyMap<string, GraphModel['nodes'][number]>>(new Map());
  const timelineModel = useMemo(() => {
    if (!timeline) return EMPTY_MODEL;
    const next = detachedModel(model, timelineNodes.current);
    timelineNodes.current = next.byId;
    return next;
  }, [model, timeline]);
  const entityGroups = useMemo<GraphGroup[]>(() => {
    if ((!showEntityOutlines && outlinedEntityIds.size === 0) || collapsed || publicView) return [];
    const out: GraphGroup[] = [];
    for (const graph of graphEntities.data?.entities ?? []) {
      if (!showEntityOutlines && !outlinedEntityIds.has(graph.entity.id)) continue;
      const nodes = (entityMembers.get(graph.entity.id) ?? []).filter((id) => !entityHiddenNodes.has(id));
      if (nodes.length === 0) continue;
      out.push({
        id: entityNodeId(graph.entity.id),
        name: graph.entity.name,
        color: nextGroupColor(out),
        nodes,
        txs: [],
        hidden: false,
      });
    }
    return out;
  }, [displayMode, entityHiddenNodes, entityMembers, graphEntities.data, outlinedEntityIds, publicView, showEntityOutlines]);
  const canvasGroups = useMemo(() => (entityGroups.length > 0 ? [...groups, ...entityGroups] : groups), [entityGroups, groups]);
  const toggleEntityOutline = useCallback((id: string) => {
    setOutlinedEntityIds((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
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
    const addresses = group.nodes.filter((id) => !isEntityNode(id));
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
      const known = bundles.get(key);
      if (known) {
        if (!known.lines.includes(line)) known.lines.push(line);
        known.relation = true;
      } else {
        bundles.set(key, { id: key, from, to, lines: [line], relation: true });
      }
    }
    return [...bundles.values()];
  }, [graphEntities.data]);
  const canvasEntityLinks = useMemo<CanvasEntityLink[]>(() => {
    if (!showEntityLinks || publicView) return [];
    return relationLinks((entityId) => {
      if (collapsed) {
        const id = entityNodeId(entityId);
        return model.byId.has(id) ? id : null;
      }
      const members = entityMembers.get(entityId);
      if (!members || members.length === 0) return null;
      return members.reduce((best, id) => ((model.byId.get(id)?.degree ?? 0) > (model.byId.get(best)?.degree ?? 0) ? id : best));
    });
  }, [collapsed, entityMembers, model, publicView, relationLinks, showEntityLinks]);
  const entitiesLinks = useMemo<CanvasEntityLink[]>(() => relationLinks((entityId) => {
    const id = entityNodeId(entityId);
    return entitiesModel.byId.has(id) ? id : null;
  }), [entitiesModel, relationLinks]);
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
    const known = (id: string) => model.byId.has(id) || entitiesModel.byId.has(id);
    if (selectedId && !known(selectedId)) setSelectedId(null);
    setSelectedIds((current) => {
      const next = new Set([...current].filter(known));
      return next.size === current.size ? current : next;
    });
    setSelectedLinkIds((current) => {
      if (current.size === 0) return current;
      const live = new Set([...model.links, ...entitiesModel.links].map((link) => link.id));
      const next = new Set([...current].filter((id) => live.has(id)));
      return next.size === current.size ? current : next;
    });
    if (sheetScope && !model.byId.has(sheetScope)) setSheetScope(null);
  }, [entitiesModel, model, selectedId, sheetScope]);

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
  const selectionResult = useMemo(() => (focusResult ? null : selectionFocus(model, selectedIds, selectedLinkIds)), [focusResult, model, selectedIds, selectedLinkIds]);
  const fade = useMemo(() => {
    if (focusResult) return { nodes: focusResult.nodes, links: focusResult.links, opacity: 1 - DIM, blur: 0 };
    const tracing = traceMode && hasMarks;
    if (!tracing && !selectionResult) return null;
    const nodes = new Set<string>(selectionResult?.nodes ?? []);
    const links = new Set<string>(selectionResult?.links ?? []);
    if (tracing) {
      for (const id of marked.nodes) nodes.add(id);
      for (const id of marked.links) links.add(id);
      for (const link of model.links) {
        if (!marked.links.has(link.id)) continue;
        nodes.add(link.source.id);
        nodes.add(link.target.id);
      }
    }
    return { nodes, links, opacity: 1 - DIM, blur: 0 };
  }, [focusResult, hasMarks, marked, model, selectionResult, traceMode]);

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
      setBuildFeedback(null);
      dismissPanels();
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
        confirm_rpc: confirmRpc,
      };
      try {
        const payload = await fetchGraph(query, controller.signal);
        if (requestId.current !== id) return null;
        setResponse(payload);
        return payload;
      } catch (cause) {
        if (requestId.current !== id) return null;
        if (cause instanceof RpcConfirmationRequired) {
          setPending(cause.confirmation);
        } else {
          setError(cause instanceof Error ? cause.message : String(cause));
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
      setRanges(next);
      setActiveRange(next.length - 1);
    }
    setPrimed(true);
  }, [coverageLoaded, coverage]);

  useEffect(() => {
    setRanges((current) =>
      current.map((range) => {
        const next = clampRange(range, blockLimits);
        return sameRange(range, next) ? range : next;
      }),
    );
  }, [blockLimits]);

  useEffect(() => {
    if (primed) void run();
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

  const runTrace = useCallback(async (seeds: string[], settings: TraceSettings) => {
    if (seeds.length === 0 || tracing) return;
    setTraceSettings(settings);
    writeTrace(settings);
    setTracing(true);
    try {
      const layer = await fetchTaint({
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
      });
      setTraceSeeds(null);
      setResponse((current) => (current ? withoutTaint(current) : current));
      setTaintLayer((current) => mergeTraces(current, layer));
      setShowTaint(true);
      setIncrementalLayoutVersion((version) => version + 1);
      const flows = layer.taint?.flows.length ?? 0;
      const origins = layer.taint?.origins?.length ?? 0;
      setNotice(flows === 0 && origins === 0
        ? 'The trace found no tainted movement in this block range.'
        : `Trace layer: ${flows} tainted transfers${origins > 0 ? `, ${origins} sources` : ''}.`);
    } catch (cause) {
      setTraceSeeds(null);
      setNotice(cause instanceof RpcConfirmationRequired
        ? 'The trace needs blocks that are not indexed yet. Fetch the block range first, then trace again.'
        : `Trace failed: ${cause instanceof Error ? cause.message : String(cause)}`);
    } finally {
      setTracing(false);
    }
  }, [chainId, limits.maxDepth, ranges, selection, tracing]);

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
      if (roots.some((root) => root.address === nodeId)) {
        setBuildFeedback({ nodeId, kind: 'info', message: 'Already an investigation root.' });
        return;
      }
      if (roots.length >= limits.maxRoots) {
        setBuildFeedback({
          nodeId,
          kind: 'error',
          message: `At most ${limits.maxRoots} investigation roots are allowed.`,
        });
        return;
      }

      const nextRoots = [...roots, { address: nodeId, depth: 1 }];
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
    const fresh = [...selectedIds].filter((id) => !isEntityNode(id) && !roots.some((root) => root.address === id));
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

  const addressIds = useMemo(() => new Set(addressModel.nodes.map((node) => node.id)), [addressModel]);
  const seedsOf = useCallback((ids: string[]) => {
    const seeds = new Set<string>();
    for (const id of ids) {
      const entity = entityIdOf(id);
      if (entity) for (const member of entityMembers.get(entity) ?? []) seeds.add(member);
      else seeds.add(id);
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
        const reshape = event.code === 'KeyE'
          ? event.shiftKey ? shrink : grow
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
      if ((event.ctrlKey || event.metaKey) && event.code === 'KeyZ') {
        event.preventDefault();
        if (event.shiftKey) {
          const next = annotationRedo.current.pop();
          if (next) {
            annotationUndo.current.push(annotationsRef.current);
            annotationsRef.current = next;
            setAnnotations(next);
          }
        } else {
          const previous = annotationUndo.current.pop();
          if (previous) {
            annotationRedo.current.push(annotationsRef.current);
            annotationsRef.current = previous;
            setAnnotations(previous);
          }
        }
        return;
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
  }, [closeUnpinnedPanels, inspectorKept, monitorOpen, openPanel, openPanels, pending, pinned, removeSelected, reshapeSelection, selectedId, selectedIds.size, selectedLinkId, sheetOpen, shortcutsOpen]);

  const canvasState = useCallback((): CanvasState => ({
    chainId: chainId ?? defaultChain ?? 1,
    scope,
    roots,
    selection,
    ranges,
    filters: filterState,
    labelMode,
    showFlow,
    removed: removedNodeIds,
    hiddenTxs,
    groups,
    dimmed,
    annotations,
    positions: positionsOf(modelRef.current),
    graph: response,
    trace: taintLayer,
  }), [annotations, chainId, defaultChain, dimmed, filterState, groups, hiddenTxs, labelMode, ranges, removedNodeIds, response, taintLayer, roots, scope, selection, showFlow]);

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
    setRoots(document.roots);
    setRanges(document.ranges);
    setActiveRange(Math.max(document.ranges.findIndex((range) => range.from === document.selection.from && range.to === document.selection.to), 0));
    setFilterState(document.filters);
    setLabelMode(document.label_mode);
    setShowFlow(document.show_flow);
    setRemovedNodeIds(new Set(document.removed));
    setHiddenTxs(new Set(document.hidden_txs));
    setGroups(document.groups);
    setDimmed(new Set(document.dimmed));
    annotationUndo.current = [];
    annotationRedo.current = [];
    annotationsRef.current = document.annotations;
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
      annotations: document.annotations,
      positions,
      graph: document.graph,
      trace: document.trace,
    });
  }, [chainId, chains]);

  useEffect(() => {
    if (!runAfterLoad.current) return;
    runAfterLoad.current = false;
    void run();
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
  }, [account.me, chainId, updateGraphs]);

  const openCanvas = useCallback(async (id: string, at?: string): Promise<boolean> => {
    const before = canvasContext();
    try {
      const opened = await canvasApi.open(id, at);
      setCanvasContext(opened.canvas.id, opened.canvas.access !== 'view');
      const document = parseDocument(opened.document);
      const print = applyDocument(document);
      const saved = [...document.graph?.nodes ?? [], ...document.trace?.nodes ?? []];
      void refreshUserLabels([...new Set(saved.map((node) => node.address))], document.chain_id).catch(() => undefined);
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
      setCanvasContext(before);
      setNotice(`Could not open the canvas: ${errorText(cause)}`);
      return false;
    }
  }, [account.me, applyDocument, refreshUserLabels]);

  const save = useCallback(async (label?: string) => {
    if (publicView) return;
    if (!account.me) {
      setDialog('auth');
      return;
    }
    if (!canvas || canvas.access === 'view') {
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
    setGroups([]);
    setDimmed(new Set());
    annotationUndo.current = [];
    annotationRedo.current = [];
    annotationsRef.current = [];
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
      applyDocument(parseDocument(raw));
    } catch {
      return;
    }
  }, [applyDocument]);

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
    if (!canvas || canvas.access === 'view' || publicView || saving) return;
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

  const signedOut = useCallback(() => {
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
    if (action === 'claims') {
      openPanel('claims');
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
      model,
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
  }, [canvas?.title, chain, groups, hiddenTxs, model, removedNodeIds, response, roots, selection]);

  const paletteCommands = useMemo<Command[]>(() => {
    const list: Command[] = [
      { id: 'fit', group: 'View', title: 'Fit graph to screen', keys: 'f', run: () => graph.current?.fit() },
      { id: 'freeze', group: 'View', title: frozen ? 'Unfreeze layout' : 'Freeze layout', keys: 'space', run: () => setFrozen((value) => !value) },
      { id: 'theme', group: 'View', title: theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme', run: () => setTheme(theme === 'dark' ? 'light' : 'dark') },
      { id: 'monitor', group: 'View', title: monitorOpen ? 'Close RPC monitor' : 'Open RPC monitor', run: () => setMonitorOpen((value) => !value) },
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
      { id: 'graph-view', group: 'View', title: graphView ? 'Close the graph panel' : 'Open the graph panel', run: () => showCanvas('graph', !graphView) },
      { id: 'timeline', group: 'View', title: timeline ? 'Close the timeline panel' : 'Open the timeline panel', run: () => showCanvas('timeline', !timeline) },
      ...(entitiesAvailable ? [{ id: 'entities-view', group: 'View', title: entitiesView ? 'Close the entities panel' : 'Open the entities panel', run: () => showCanvas('entities', !entitiesView) }] : []),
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
      { id: 'tls', group: 'Settings', title: 'TLS deanonymization', run: () => accountAction('tls') },
    ];
    if (account.me) {
      list.push(
        { id: 'canvases', group: 'Account', title: 'Browse canvases', run: () => accountAction('canvases') },
        { id: 'save', group: 'Account', title: 'Save canvas', run: () => setDialog('save') },
        { id: 'teams', group: 'Account', title: 'Teams', run: () => accountAction('teams') },
        { id: 'labels', group: 'Account', title: 'Labels', run: () => accountAction('labels') },
        { id: 'label-sources', group: 'Account', title: 'Label sources and refetch', run: () => accountAction('label-sources') },
        { id: 'entities', group: 'Registry', title: 'Entities', run: () => accountAction('entities') },
        { id: 'entities-panel', group: 'Registry', title: 'Entities on the canvas', run: () => openPanel('entities') },
        { id: 'interplay-panel', group: 'Registry', title: 'Entity interplay analysis', run: () => openPanel('interplay') },
        { id: 'claims', group: 'Registry', title: 'Claims', run: () => accountAction('claims') },
        { id: 'registry', group: 'Registry', title: 'Registry settings', run: () => accountAction('registry') },
        { id: 'profile', group: 'Account', title: 'Profile', run: () => accountAction('profile') },
        { id: 'logout', group: 'Account', title: 'Sign out', run: () => accountAction('logout') },
      );
    } else if (account.config?.enabled) {
      list.push({ id: 'signin', group: 'Account', title: 'Sign in', run: () => setDialog('auth') });
    }
    const paletteHotkeys: Record<string, HotkeyId> = {
      theme: 'theme', monitor: 'monitor', 'zoom-in': 'zoom-in', 'zoom-out': 'zoom-out', flow: 'flow', unpin: 'unpin',
      'export-png': 'export-png', 'export-json': 'export-json', canvases: 'canvases', save: 'save', teams: 'teams',
      labels: 'labels-mine', entities: 'entities', claims: 'claims', registry: 'registry', rpc: 'rpc', tls: 'tls-deanon',
    };
    return list.map((command) => {
      const hotkey = paletteHotkeys[command.id];
      return hotkey && !command.keys ? { ...command, keys: hotkeyLabel(hotkey) } : command;
    });
  }, [account.me, account.config?.enabled, accountAction, clearTaint, exportJson, frozen, hasTaint, monitorOpen, newEmptyCanvas, openPanel, screenerChain, setTheme, showEntityLinks, showEntityOutlines, showFlow, showTaint, autoFetchLabels, showTransfers, showCanvas, sweepBlocks, theme, timeline, graphView]);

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

  const backgroundScan = !loading
    ? monitor.scans.find((job) => job.running && job.chain_id === chainId) ?? null
    : null;

  const backgroundScanId = backgroundScan?.id ?? null;
  useEffect(() => {
    if (backgroundScanId !== null) setScanHidden(false);
  }, [backgroundScanId]);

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
  const hasGraph = model.nodes.length > 0;
  const canvasAddresses = useMemo(() => model.nodes.map((node) => node.id).filter((id) => !isEntityNode(id)), [model]);
  const applyStoredLabels = useCallback((stored: SourcedLabel[]) => {
    if (stored.length === 0) return;
    const byAddress = new Map<string, AddressLabel[]>();
    for (const label of stored) {
      const key = label.address.toLowerCase();
      const list = byAddress.get(key) ?? [];
      list.push({ value: label.value, source: label.source });
      byAddress.set(key, list);
    }
    updateGraphs((current) => {
      let changed = false;
      const nodes = current.nodes.map((node) => {
        const fresh = byAddress.get(node.address.toLowerCase());
        if (!fresh) return node;
        const merged = [...node.labels];
        for (const label of fresh) {
          if (!merged.some((known) => known.value === label.value && known.source === label.source)) merged.push(label);
        }
        if (merged.length === node.labels.length) return node;
        changed = true;
        return { ...node, labels: merged };
      });
      return changed ? { ...current, nodes } : current;
    });
  }, [updateGraphs]);
  const selectedAddressIds = useMemo(() => [...selectedIds].filter((id) => !isEntityNode(id) && model.byId.has(id)), [selectedIds, model]);
  const labelFetch = useLabelFetch({
    chainId,
    signedIn: !!account.me && !publicView,
    auto: autoFetchLabels,
    canvasAddresses,
    onStored: applyStoredLabels,
  });

  const inspectorOpen = !!selectedNode || selectedIds.size > 1 || !!selectedLink || inspectorKept || pinned.includes('inspector');
  const openWindows: string[] = [
    ...(graphView ? [CANVAS_WINDOW.graph] : []),
    ...(timeline ? [CANVAS_WINDOW.timeline] : []),
    ...(entitiesShown ? [CANVAS_WINDOW.entities] : []),
    ...openPanels,
    ...(inspectorOpen ? ['inspector'] : []),
    ...(monitorOpen ? ['monitor'] : []),
    ...(hasGraph && sheetOpen ? ['transactions'] : []),
  ];
  openWindowsRef.current = openWindows;
  const toggleWindow = (id: string, isOpen: boolean, open: () => void, close: () => void) => {
    if (isOpen && isShown(dockStore.getState(), new Set(openWindows), id)) {
      close();
      return;
    }
    open();
    dockStore.dispatch({ type: 'activate', id });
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
  const editable = !canvas || canvas.access !== 'view';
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
      active: openPanels.includes('addresses') || openPanels.includes('advanced') || openPanels.includes('timeline') || openPanels.includes('filters') || openPanels.includes('groups') || openPanels.includes('entities') || openPanels.includes('registry') || openPanels.includes('claims') || openPanels.includes('labelsrc') || openPanels.includes('interplay') || openPanels.includes('smartimport'),
      badge: filterActivity.activeFilterCount + groups.length + (removedNodeIds.size > 0 || hiddenTxs.size > 0 ? 1 : 0),
      items: [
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
        'separator',
        { id: 'find', label: 'Find wallet', icon: <IconSearch />, keys: hotkeyLabel('find'), disabled: !hasGraph, onClick: () => setCanvasSearchOpen(true) },
        {
          id: 'transactions',
          label: 'Transactions',
          icon: <IconRows />,
          keys: hotkeyLabel('transactions'),
          active: sheetOpen,
          disabled: !hasGraph,
          onClick: () => toggleWindow('transactions', sheetOpen, () => {
            setSheetScope(null);
            setSheetLinkScope(null);
            setSheetOpen(true);
          }, () => setSheetOpen(false)),
        },
      ],
    },
    {
      id: 'view',
      label: 'View',
      icon: <IconEye />,
      active: openPanels.includes('display') || openPanels.includes('focus') || openPanels.includes('legend') || openPanels.includes('stats') || openPanels.includes('tls'),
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
        panelItem('display', 'View settings…', <IconEye />, { hint: 'Display mode, labels, edges and entity overlays' }),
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
              ? `${canvas.title} · v${canvas.version}${canvasStatus ? ` · ${canvasStatus}` : ''}${canvas.access === 'view' ? ' · view only' : ''}`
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
        ...(monitor.scans.some((job) => job.running)
          ? [{ id: 'progress', label: 'Show fetch progress', icon: <IconDownload />, onClick: () => setScanHidden(false) } as RailEntry]
          : []),
        ...(accountOn && account.me
          ? [
              ...(account.config?.personal_rpc ? [{ id: 'rpc', label: 'My RPC nodes', icon: <IconServer />, keys: hotkeyLabel('rpc'), onClick: () => accountAction('rpc') } as RailEntry] : []),
              { id: 'tls-deanon', label: 'TLS deanon', icon: <IconTarget />, keys: hotkeyLabel('tls-deanon'), onClick: () => accountAction('tls') } as RailEntry,
            ]
          : []),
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
            { id: 'my-labels', label: 'My labels', icon: <IconTag />, keys: hotkeyLabel('labels-mine'), onClick: () => accountAction('labels') },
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
    dockStore.dispatch({ type: 'activate', id: 'transactions' });
  };

  const renderWorkspace = (panel: WorkspacePanel) => (
    <WorkspacePanelBody
      panel={panel}
      model={model}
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
          edges={visibleResponse?.edges ?? []}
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
          canvas={{ valueAddresses, isHighlighted, onHighlight: highlightAddresses, onUnhighlight: unhighlightAddresses, selectedEntities }}
        />
      )}
      claimsPanel={panel === 'claims' && account.me && <ClaimsPanel me={account.me} onOpenEntity={openEntity} />}
      labelSourcesPanel={panel === 'labelsrc' && account.me && <LabelSourcesPanel chains={chains} chainId={chainId} canvasAddresses={canvasAddresses} selectedAddresses={selectedAddressIds} labelFetch={labelFetch} />}
      smartImportPanel={panel === 'smartimport' && (screenerChain ? (
        <SmartImportPanel
          key={screenerChain.chain_id}
          chain={screenerChain}
          initialAddress={selectedId && !isEntityNode(selectedId) ? selectedId : null}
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
      displayPanel={panel === 'display' && (
        <DisplayPanel
          enabled={hasGraph || shownAddressModel.nodes.length > 0 || roots.length > 0}
          modes={displayModes}
          mode={displayMode}
          onModeChange={(id) => setDisplayMode(id as DisplayMode)}
          labels={LABEL_OPTIONS}
          labelMode={labelMode}
          onLabelModeChange={(id) => setLabelMode(id as LabelMode)}
          layoutToggles={[
            { id: 'graph-view', label: 'Graph panel', hint: 'The force-directed graph of addresses and transfers', checked: graphView, onChange: (on: boolean) => showCanvas('graph', on) },
            { id: 'timeline', label: 'Timeline panel', hint: 'A second panel with the graph laid out along block time: one row per wallet, every transaction a vertical line', checked: timeline, onChange: (on: boolean) => showCanvas('timeline', on) },
            ...(entitiesAvailable ? [{ id: 'entities-view', label: 'Entities panel', hint: 'A separate panel with only entities: link them by dragging one onto another', checked: entitiesView, onChange: (on: boolean) => showCanvas('entities', on) }] : []),
            { id: 'block-stripes', label: 'Block stripes', hint: 'Translucent stripes that tell neighbouring blocks apart', checked: blockStripes, disabled: !timeline, onChange: setBlockStripes },
            { id: 'block-uniform', label: 'Equal block width', hint: 'Give every block the width of the widest one', checked: blockUniform, disabled: !timeline, onChange: setBlockUniform },
            { id: 'block-numbers', label: 'Block numbers', hint: 'Write a faint large block number in the middle of every block', checked: blockNumbers, disabled: !timeline, onChange: setBlockNumbers },
            { id: 'block-full', label: 'Full block number', hint: 'Off shows only the digits that change during the investigation', checked: blockFull, disabled: !timeline || !blockNumbers, onChange: setBlockFull },
          ]}
          toggles={[
            { id: 'flow', label: 'Flow animation', hint: 'Animate movement along edges', checked: showFlow, onChange: setShowFlow },
            { id: 'auto-labels', label: 'Fetch labels automatically', hint: 'Ask the label providers in the background for addresses that join the canvas', checked: autoFetchLabels, onChange: setAutoFetchLabels },
            { id: 'transfers', label: 'Money flows', hint: 'Draw transfer edges between addresses', checked: showTransfers, onChange: setShowTransfers },
            { id: 'taint', label: 'Show traces', hint: 'Draw traced links over the graph; turning it off hides them without losing them', checked: showTaint, onChange: setShowTaint },
          ]}
          markToggles={[
            { id: 'trace-mode', label: 'Manual trace mode', hint: 'Dim everything except the marked nodes and edges', checked: traceMode, onChange: setTraceMode },
          ]}
          entityToggles={accountOn && account.me && !publicView ? [
            { id: 'outlines', label: 'Outline entities', hint: 'Draw an outline around the addresses of every entity', checked: showEntityOutlines, disabled: collapsed, onChange: setShowEntityOutlines },
            { id: 'links', label: 'Entity data links', hint: 'Dashed lines between entities that are related or share identity data', checked: showEntityLinks, onChange: setShowEntityLinks },
          ] : []}
          addressForm={chainFamily() === 'tron' ? { hex: addressForm === 'hex', onChange: (hex) => setAddressForm(hex ? 'hex' : 'auto') } : undefined}
        />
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
          scannable={[...selectedIds].filter((id) => !isEntityNode(id) && !roots.some((root) => root.address === id)).length}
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
            <div className="mt-1 text-sm font-semibold">{graphEntity?.entity.name ?? selectedNode.systemLabels[0]?.value}</div>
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
    if (selectedNode) {
      return (
        <DetailsDrawer
          node={selectedNode}
          model={model}
          onSelect={select}
          onBuildFromHere={() => void buildFromHere(selectedNode.id)}
          buildingFromHere={buildingFromId === selectedNode.id}
          buildFromHereDisabled={
            loading || roots.some((root) => root.address === selectedNode.id)
          }
          buildFromHereHint={
            roots.some((root) => root.address === selectedNode.id)
              ? 'Already an investigation root.'
              : null
          }
          buildFeedback={
            buildFeedback?.nodeId === selectedNode.id
              ? { kind: buildFeedback.kind, message: buildFeedback.message }
              : null
          }
          onCenter={(id) => graph.current?.centerOn(id)}
          onShowTransactions={() => showTransactions(selectedNode.id, null)}
          onTrace={publicView ? undefined : () => setTraceSeeds([selectedNode.id])}
          tracing={tracing}
          chain={chain}
          actionsSlot={(
            <div className="mt-2 grid gap-1.5 border-t border-hairline pt-2">
              <GroupPicker groups={groups} onPick={(target) => groupItems(target, [selectedNode.id], [])} />
              <Button variant="ghost" className="px-2" title="Alt+Shift+Click on the canvas does the same" onClick={() => select(selectedNode.id, 'neighborhoodAdd')}>
                Select with its counterparties
              </Button>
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
          labelsSlot={account.config?.enabled ? (
            <>
              <NodeRegistry
                me={account.me}
                chainId={chainId}
                address={selectedNode.id}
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
          groups={groups}
          onGroup={(target) => groupItems(target, [], selectedLink.txs.map((tx) => tx.tx_hash))}
          onHide={() => hideTxs(selectedLink.txs.map((tx) => tx.tx_hash))}
          onPickTag={(tag) => setFilterState((current) => ({ ...current, tag }))}
          onShowTransactions={() => showTransactions(null, selectedLink.id)}
        />
      );
    }
    return (
      <p className="m-0 p-4 text-xs leading-relaxed text-text-muted">Select a node or a transfer to see its details here.</p>
    );
  };

  const renderCanvas = (layout: CanvasKind) => {
    const main = layout === 'graph';
    const entities = layout === 'entities';
    return (
      <div className="absolute inset-0" onPointerDownCapture={() => { focusedCanvas.current = layout; }}>
        <GraphCanvas
          model={main ? model : entities ? entitiesModel : timelineModel}
          palette={palette}
          selectedId={selectedId}
          selectedIds={selectedIds}
          selectedLinkIds={selectedLinkIds}
          marked={hasMarks ? marked : null}
          nodeLabels={entities ? entitiesLabels : nodeLabels}
          annotationTool={main ? annotationTool : 'select'}
          annotations={main ? annotations : NO_ANNOTATIONS}
          onAnnotationsChange={main ? changeAnnotations : ignoreAnnotations}
          annotationStyle={annotationStyle}
          searchMatches={searchMatches}
          deanon={tlsLinks.score}
          ipLinks={tlsLinks.byAddress}
          entityInfo={entities ? entitiesInfo : nodeEntities}
          labelMode={labelMode}
          showGrid
          showFlow={showFlow}
          frozen={frozen}
          incrementalLayoutVersion={incrementalLayoutVersion}
          restoredLayoutVersion={main ? restoredLayoutVersion : 0}
          groups={entities ? NO_GROUPS : canvasGroups}
          fade={fade}
          showTransfers={showTransfers}
          entityLinks={entities ? entitiesLinks : canvasEntityLinks}
          layout={entities ? 'graph' : layout}
          blockStripes={blockStripes}
          blockNumbers={blockNumbers}
          blockFull={blockFull}
          blockUniform={blockUniform}
          onSelect={select}
          onSelectLink={selectLink}
          onSelectMany={selectMany}
          onConnect={(main || entities) && account.me && !publicView ? connectEntities : undefined}
          connectMode={entities && linkTool}
          cameraKey={CANVAS_CAMERA_KEY[layout]}
          hoverBus={canvasHover}
          resolveFocus={resolveFocus}
          handle={canvasHandles[layout]}
        />
        {entities && (
          <div className="pointer-events-none absolute left-2 top-2 z-10 flex items-center gap-1 text-xs text-text-secondary">
            <Button
              variant="ghost"
              className={cx('pointer-events-auto h-7 px-2', linkTool && 'text-accent')}
              aria-pressed={linkTool}
              title={linkTool ? 'Dragging an entity onto another relates them. Turn off to move entities.' : 'Dragging moves entities. Hold Alt and drag to relate them.'}
              onClick={() => setLinkTool(!linkTool)}
            >
              {linkTool ? 'Drag to relate: on' : 'Drag to relate: off'}
            </Button>
            {entitiesModel.nodes.length === 0 && <span className="px-2">No entities among these addresses yet</span>}
          </div>
        )}
      </div>
    );
  };

  const dockWindows: DockWindow[] = [
    {
      id: CANVAS_WINDOW.graph,
      title: 'Graph',
      icon: <IconGraph />,
      keep: true,
      render: () => renderCanvas('graph'),
      onClose: () => showCanvas('graph', false),
    },
    {
      id: CANVAS_WINDOW.timeline,
      title: 'Timeline',
      icon: <IconLanes />,
      keep: true,
      render: () => renderCanvas('timeline'),
      onClose: () => showCanvas('timeline', false),
    },
    {
      id: CANVAS_WINDOW.entities,
      title: 'Entities',
      icon: <IconUsers />,
      keep: true,
      render: () => renderCanvas('entities'),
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
      id: 'transactions',
      title: 'Transactions',
      icon: <IconRows />,
      render: () => (
        <TxSheet
          model={model}
          scope={sheetScope}
          linkScope={sheetLinkScope}
          onScopeClear={() => { setSheetScope(null); setSheetLinkScope(null); }}
          groups={groups}
          onHideTxs={hideTxs}
          onGroupTxs={(target, hashes) => groupItems(target, [], hashes)}
          onSelect={(id) => {
            dismissPanels();
            setSelectedId(id);
            graph.current?.centerOn(id);
          }}
        />
      ),
      onClose: () => setSheetOpen(false),
    },
  ];

  const togglePanelHotkey = (id: WorkspacePanel) => () => toggleWindow(id, openPanels.includes(id), () => openPanel(id), () => closePanel(id));
  const cycleLabels = () => setLabelMode(labelCycle[labelMode]);
  const accountHotkey = (action: AccountAction, enabled = true) => (accountOn && account.me && enabled ? () => accountAction(action) : undefined);
  const candidates: Array<[HotkeyId, (() => void) | undefined]> = [
    ['zoom-in', hasGraph ? () => graph.current?.zoomBy(1.35) : undefined],
    ['zoom-out', hasGraph ? () => graph.current?.zoomBy(1 / 1.35) : undefined],
    ['unpin', hasGraph ? () => graph.current?.unpinAll() : undefined],
    ['mark-selection', hasGraph && (selectedIds.size > 0 || selectedLinkIds.size > 0) ? toggleMark : undefined],
    ['flow', hasGraph ? () => setShowFlow(!showFlow) : undefined],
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
    ['panel-display', togglePanelHotkey('display')],
    ['monitor', () => toggleWindow('monitor', monitorOpen, () => setMonitorOpen(true), () => setMonitorOpen(false))],
    ['transactions', hasGraph ? () => {
      setSheetScope(null);
      setSheetLinkScope(null);
      setSheetOpen(!sheetOpen);
    } : undefined],
    ['export-png', hasGraph ? () => graph.current?.exportPng('ledgerscope.png') : undefined],
    ['export-json', hasGraph ? exportJson : undefined],
    ['snapshot', editable && canvas && saveState !== 'saving' && accountOn ? () => setDialog('snapshot') : undefined],
    ['canvases', accountOn && account.me ? () => setDialog('canvases') : undefined],
    ['entities', accountHotkey('entities')],
    ['claims', accountHotkey('claims')],
    ['registry', accountHotkey('registry')],
    ['labels-mine', accountHotkey('labels')],
    ['teams', accountHotkey('teams')],
    ['rpc', accountHotkey('rpc', !!account.config?.personal_rpc)],
    ['tls-deanon', accountHotkey('tls')],
  ];
  hotkeyActions.current = Object.fromEntries(candidates.filter((entry): entry is [HotkeyId, () => void] => entry[1] !== undefined));

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <TopBar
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
            model={shownAddressModel}
            chain={chain}
            span={selection}
            canvasTitle={canvas?.title ?? null}
            selected={[...selectedIds]}
            entities={publicView ? [] : graphEntities.data?.entities ?? []}
            owner={publicView ? new Map() : graphEntities.owner}
            groups={groups}
            links={publicView ? [] : graphEntities.data?.links ?? []}
            author={account.me?.user.name ?? ''}
            snapshot={(addresses, entities) => graph.current?.snapshot((id) => addresses.has(id) || (isEntityNode(id) && entities.has(entityIdOf(id) ?? ''))) ?? null}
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
            onConfirm={() => void run(true).then((payload) => {
              void refreshCoverage();
              finishImport(payload);
            })}
            onCancel={() => {
              importFollowUp.current = null;
              setPending(null);
            }}
          />
        )}

        {loading && (
          <div className="pointer-events-none absolute bottom-[var(--sheet-h)] left-[var(--investigation-w)] right-[var(--inspector-w)] top-0 z-11 grid place-content-center justify-items-center p-6 text-center">
            <Panel className="pointer-events-auto grid w-[min(440px,calc(100vw-48px))] grid-cols-[minmax(0,1fr)] justify-items-center gap-2 px-6 py-[22px]">
              <div className="size-[22px] animate-spin-exact rounded-full border-2 border-hairline-strong border-t-accent" aria-hidden="true" />
              <h2 className="m-0 text-base font-semibold">{activeScan ? (activeScan.source === 'dataset' ? 'Fetching blocks from the AWS dataset' : 'Fetching blocks over RPC') : 'Building investigation graph'}</h2>
              {activeScan ? (
                <ScanProgress job={activeScan} calls={monitor.calls} onOpenMonitor={() => setMonitorOpen(true)} />
              ) : activeBuild ? (
                <BuildProgress job={activeBuild} sweep={scope === 'blocks'} />
              ) : (
                <p className="m-0 text-[13px] text-text-secondary">
                  Stored blocks answer immediately. Missing live blocks can take longer over JSON-RPC.
                </p>
              )}
              <Button className="mt-1" onClick={stopFetching}>
                {activeScan ? 'Stop fetching' : 'Cancel'}
              </Button>
            </Panel>
          </div>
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
            }}
            onClose={() => setCanvasSearchOpen(false)}
          />
        )}

        {backgroundScan && !scanHidden && (
          <Panel
            className="absolute left-1/2 top-3 z-20 grid w-[min(420px,calc(100vw-120px))] -translate-x-1/2 gap-2 px-4 py-3 shadow-pop"
            role="status"
            aria-label="Blocks being fetched"
          >
            <div className="flex items-center justify-between gap-2">
              <h2 className="m-0 text-[13px] font-semibold">Fetching blocks in the background</h2>
              <Button variant="ghost" className="h-7 px-2 text-xs" onClick={() => setScanHidden(true)}>Hide</Button>
            </div>
            <ScanProgress job={backgroundScan} calls={monitor.calls} onOpenMonitor={() => setMonitorOpen(true)} />
          </Panel>
        )}

        <LabelFetchIndicator fetch={labelFetch} />
        {account.me && <RpcDiscoveryIndicator chains={chains} onOpen={() => openPanel('rpc')} />}

        {notice && (
          <Panel className="absolute bottom-[calc(var(--sheet-h)+108px)] left-1/2 z-40 flex max-w-[560px] -translate-x-1/2 items-center gap-3 px-4 py-2.5 text-xs text-text-secondary shadow-pop" role="status">
            <span>{notice}</span>
            <Button variant="ghost" className="h-7 px-2" onClick={() => setNotice(null)}>Dismiss</Button>
          </Panel>
        )}
        <div className="absolute bottom-[var(--sheet-h)] left-[var(--investigation-w)] right-0 z-10 w-fit max-w-[calc(100%-var(--investigation-w)-var(--inspector-w))]">
          <IndexedStrip coverage={coverage} />
        </div>
      </DockArea>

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
            if (canvas && saveState === 'dirty' && autosavedPrint.current !== currentPrint && !window.confirm('Your canvas has changes that are not saved or autosaved yet. Open another one anyway?')) return;
            void openCanvas(picked.id, at);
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
          onTrace={(settings) => void runTrace(traceSeeds, settings)}
          onClose={() => setTraceSeeds(null)}
        />
      )}
      {dialog === 'registry' && account.me && (
        <RegistrySettingsDialog me={account.me} onClose={() => setDialog(null)} />
      )}
      {dialog === 'info' && account.me && (
        <InfoDialog onClose={() => setDialog(null)} />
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
