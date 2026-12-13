import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';

import { ApiError, RpcConfirmationRequired, fetchChains, fetchCoverage, fetchGraph, fetchHead, fetchHistogram } from './api/client';
import { canvasApi, isUserLabelSource, labelApi, type CanvasInfo, type CanvasVersion, type Me, type OwnerRequest, type UserLabel } from './api/account';
import type {
  ChainInfo,
  CoverageResponse,
  GraphResponse,
  GraphRoot,
  GraphScope,
  HistogramResponse,
  RpcConfirmation,
} from './api/types';
import { DetailsDrawer } from './components/DetailsDrawer';
import { EdgeInspector } from './components/ContextInspector';
import { MultiInspector } from './components/multi/MultiInspector';
import {
  IconArrow, IconBuilding, IconDownload, IconEllipse, IconEye, IconFilter, IconFit, IconFlow, IconFolder, IconFreeze,
  IconGroups, IconInbox, IconJson, IconLabels, IconLegend, IconLine, IconOverview, IconPencil, IconPointer, IconPulse,
  IconRectangle, IconRows, IconSave, IconSearch, IconServer, IconSettings, IconShare, IconSnapshot, IconTag, IconTarget,
  IconText, IconTimeline, IconUnpin, IconUsers, IconZoomIn, IconZoomOut,
} from './components/Icons';
import { DockArea, type DockWindow } from './components/dock/DockArea';
import { createDockStore, isShown, useDockStore, type DockLayout } from './components/dock/layout';
import { RailMenu, type RailGroup, type RailEntry } from './components/RailMenu';
import { AnnotatePanel } from './components/AnnotatePanel';
import { FocusControl } from './components/FocusControl';
import { TxSheet } from './components/TxSheet';
import { useAddressForm } from './lib/useAddressForm';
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
import { ShortcutsHelp } from './components/ShortcutsHelp';
import { CanvasSearch } from './components/CanvasSearch';
import { searchNodes } from './lib/nodeSearch';
import { AccountMenu, type AccountAction } from './components/account/AccountMenu';
import { AuthDialog } from './components/account/AuthDialog';
import { type SaveState } from './components/account/CanvasControls';
import { CanvasesDialog } from './components/account/CanvasesDialog';
import { InfoDialog } from './components/account/InfoDialog';
import { LabelsDialog } from './components/account/LabelsDialog';
import { RpcNodesDialog } from './components/account/RpcNodesDialog';
import { TlsDeanonDialog } from './components/account/TlsDeanonDialog';
import { NodeLabels } from './components/account/NodeLabels';
import { ProfileDialog } from './components/account/ProfileDialog';
import { SaveCanvasDialog } from './components/account/SaveCanvasDialog';
import { SnapshotDialog } from './components/account/SnapshotDialog';
import { ShareDialog } from './components/account/ShareDialog';
import { TeamsDialog } from './components/account/TeamsDialog';
import { NodeRegistry } from './components/registry/NodeRegistry';
import { EntitiesDialog } from './components/registry/EntitiesDialog';
import { ClusterDialog } from './components/registry/ClusterDialog';
import { ClaimsDialog } from './components/registry/ClaimsDialog';
import { RegistrySettingsDialog } from './components/registry/RegistrySettingsDialog';
import type { AddressInfo } from './api/registry';
import { errorText } from './components/Modal';
import { MonitorPanel } from './components/monitor/MonitorPanel';
import { BuildProgress } from './components/monitor/BuildProgress';
import { ScanProgress } from './components/monitor/ScanProgress';
import { Button, Kbd, Panel } from './components/ui';
import { GraphCanvas, type GraphHandle } from './graph/GraphCanvas';
import { DEFAULT_ANNOTATION_STYLE, type Annotation, type AnnotationStyle, type AnnotationTool } from './graph/annotations';
import type { LabelMode } from './graph/draw';
import { getNodeDisplayName, truncateCanvasLabel } from './graph/labels';
import {
  DEFAULT_FILTERS,
  EMPTY_MODEL,
  buildGraph,
  positionsOf,
  withoutNodes,
  type GraphFilters,
  type GraphModel,
  type NodePosition,
} from './graph/model';
import { clampRange, indexedWithin, sameRange, type BlockLimits, type BlockSpan } from './lib/blockRange';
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
import { readLastCanvas, readSession, writeLastCanvas, writeSession } from './lib/session';
import { applySelection, component, grow, invert, neighborsOnly, shrink, type SelectMode } from './lib/selection';
import { useAccount } from './lib/useAccount';
import { useTlsLinks } from './lib/useTlsLinks';
import { addToGroup, hiddenSets, withoutTxs, type GraphGroup } from './lib/groups';
import { downloadJson, graphExport } from './lib/exportGraph';
import { focusSets, readFocus, writeFocus, type FocusSettings } from './lib/focus';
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
};

const DOCK_DEFAULTS: DockLayout = {
  groups: [
    { id: 'workspace', tabs: [...WORKSPACE_PANELS], active: 'addresses', mode: 'floating', edge: 'left', width: 300, height: 240, share: 1, rect: { x: 8, y: 6, w: 300, h: 640 }, z: 1 },
    { id: 'inspector', tabs: ['inspector'], active: 'inspector', mode: 'docked', edge: 'right', width: 264, height: 280, share: 1, rect: { x: 100_000, y: 8, w: 300, h: 600 }, z: 2 },
    { id: 'monitor', tabs: ['monitor'], active: 'monitor', mode: 'docked', edge: 'bottom', width: 420, height: 220, share: 1, rect: { x: 100_000, y: 8, w: 520, h: 640 }, z: 3 },
    { id: 'transactions', tabs: ['transactions'], active: 'transactions', mode: 'docked', edge: 'bottom', width: 420, height: 220, share: 1, rect: { x: 100_000, y: 100_000, w: 820, h: 320 }, z: 4 },
  ],
  pinned: ['transactions'],
  collapsed: [],
};

const dockStore = createDockStore(DOCK_DEFAULTS, 'ledgerscope:dock:v1');
const selectPinned = (layout: DockLayout) => layout.pinned;
type Dialog = 'auth' | 'profile' | 'teams' | 'canvases' | 'labels' | 'rpc' | 'tls' | 'info' | 'save' | 'snapshot' | 'share' | 'entities' | 'claims' | 'registry' | 'cluster';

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

function urlParam(name: string): string | null {
  return new URLSearchParams(window.location.search).get(name);
}

function setUrlParam(name: string, value: string | null) {
  const url = new URL(window.location.href);
  for (const key of ['canvas', 'share']) url.searchParams.delete(key);
  if (value) url.searchParams.set(name, value);
  window.history.replaceState(null, '', url);
}

function withUserLabels(graph: GraphResponse, fresh: Map<string, UserLabel[]>): GraphResponse {
  return {
    ...graph,
    nodes: graph.nodes.map((node) => {
      const mine = fresh.get(node.address.toLowerCase());
      if (!mine) return node;
      const ordered = [...mine].sort((a, b) => Number(a.owner.kind === 'team') - Number(b.owner.kind === 'team'));
      return {
        ...node,
        labels: [
          ...ordered.map((label) => ({ value: label.value, source: label.owner.kind === 'team' ? `team:${label.owner.team_name ?? ''}` : 'you' })),
          ...node.labels.filter((label) => !isUserLabelSource(label.source)),
        ],
      };
    }),
  };
}

const REGISTRY_SOURCE = 'registry:';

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
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [selectedLinkId, setSelectedLinkId] = useState<string | null>(null);
  const [removedNodeIds, setRemovedNodeIds] = useState<Set<string>>(() => new Set());
  const [hiddenTxs, setHiddenTxs] = useState<Set<string>>(() => new Set());
  const [groups, setGroups] = useState<GraphGroup[]>([]);
  const [focus, setFocus] = useState<FocusSettings>(readFocus);
  const [dimmed, setDimmed] = useState<Set<string>>(() => new Set());
  const [annotations, setAnnotations] = useState<Annotation[]>(readAnnotations);
  const [annotationTool, setAnnotationTool] = useState<AnnotationTool>('select');
  const [annotationStyle, setAnnotationStyle] = useState<AnnotationStyle>(DEFAULT_ANNOTATION_STYLE);
  const [labelMode, setLabelMode] = useState<LabelMode>('auto');
  const [showFlow, setShowFlow] = useState(true);
  const [frozen, setFrozen] = useState(false);
  const [openPanels, setOpenPanels] = useState<WorkspacePanel[]>([]);
  const openPanelsRef = useRef(openPanels);
  openPanelsRef.current = openPanels;
  const [monitorOpen, setMonitorOpen] = useState(false);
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
  const [clusterTarget, setClusterTarget] = useState<string | null>(null);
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

  const graph = useRef<GraphHandle | null>(null);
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
  const visibleResponse = useMemo(() => (response ? withoutTxs(response, hidden.txs) : null), [hidden.txs, response]);
  const rawModel = useMemo(() => {
    if (!visibleResponse) return EMPTY_MODEL;
    const previous = restored.current ?? (modelRef.current.nodes.length > 0 ? positionsOf(modelRef.current) : undefined);
    return buildGraph(visibleResponse, filters, previous);
  }, [visibleResponse, filters]);

  useEffect(() => {
    if (rawModel.nodes.length > 0) restored.current = null;
  }, [rawModel]);
  const model = useMemo(() => withoutNodes(rawModel, hidden.nodes), [rawModel, hidden.nodes]);
  const nodeLabels = useMemo(() => new Map(
    model.nodes.map((node) => [node.id, truncateCanvasLabel(getNodeDisplayName(node))] as const),
  ), [model]);

  useEffect(() => {
    modelRef.current = model;
  }, [model]);

  useEffect(() => {
    if (selectedId && !model.byId.has(selectedId)) setSelectedId(null);
    setSelectedIds((current) => {
      const next = new Set([...current].filter((id) => model.byId.has(id)));
      return next.size === current.size ? current : next;
    });
    if (selectedLinkId && !model.links.some((link) => link.id === selectedLinkId)) setSelectedLinkId(null);
    if (sheetScope && !model.byId.has(sheetScope)) setSheetScope(null);
  }, [model, selectedId, selectedLinkId, sheetScope]);

  const searchHits = useMemo(() => searchNodes(model, search), [search, model]);
  const searchMatches = useMemo(() => new Set(searchHits.map((hit) => hit.node.id)), [searchHits]);

  const focusResult = useMemo(() => focusSets(model, focus, {
    roots: new Set(roots.map((root) => root.address.toLowerCase())),
    selected: selectedIds,
    grouped: new Set(groups.filter((group) => !group.hidden).flatMap((group) => group.nodes)),
    searchMatches,
    dimmed,
  }), [dimmed, focus, groups, model, roots, searchMatches, selectedIds]);
  const fade = useMemo(
    () => (focusResult ? { nodes: focusResult.nodes, links: focusResult.links, opacity: focus.opacity, blur: focus.blur } : null),
    [focus.blur, focus.opacity, focusResult],
  );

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
    async (confirmRpc = false, requestedRoots = roots): Promise<GraphResponse | null> => {
      if (scope !== 'blocks' && requestedRoots.length === 0) return null;
      const id = (requestId.current += 1);
      inFlight.current?.abort();
      const controller = new AbortController();
      inFlight.current = controller;
      setError(null);
      setPending(null);
      setBuildFeedback(null);
      dismissPanels();
      setLoading(true);
      loadStartedAt.current = Date.now();

      const query = {
        chain: chainId ?? undefined,
        scope,
        roots: requestedRoots,
        from_block: Math.min(selection.from, selection.to),
        to_block: Math.max(selection.from, selection.to),
        ranges: ranges.map((range) => ({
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
      void run(false, nextRoots);
    },
    [roots, run],
  );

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
    const fresh = [...selectedIds].filter((id) => !roots.some((root) => root.address === id));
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
    setSelectedLinkId(null);
    setSelectedIds((current) => {
      const next = applySelection(current, ids, mode, modelRef.current);
      setSelectedId(next.size === 1 ? [...next][0] : null);
      return next;
    });
  }, [dismissPanels]);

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

  const selectLink = useCallback((id: string | null) => {
    if (id === null) {
      select(null);
      return;
    }
    dismissPanels();
    setSelectedIds(new Set());
    setSelectedId(null);
    setSelectedLinkId(id);
    dockStore.dispatch({ type: 'activate', id: 'inspector' });
  }, [dismissPanels, select]);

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
      const annotationShortcut: Record<string, AnnotationTool> = { v: 'select', t: 'text', a: 'arrow', r: 'rectangle', o: 'ellipse', p: 'pencil' };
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
  }), [annotations, chainId, defaultChain, dimmed, filterState, groups, hiddenTxs, labelMode, ranges, removedNodeIds, response, roots, scope, selection, showFlow]);

  const currentPrint = useMemo(() => fingerprint(canvasState()), [canvasState]);
  const saveState: SaveState = saving ? 'saving' : saveError ? 'error' : canvas && savedPrint === currentPrint ? 'clean' : 'dirty';

  const documentForSave = useCallback((): { document: CanvasDocument; trimmed: boolean } => {
    const state = canvasState();
    const shared = { ...state, graph: state.graph ? withoutUserLabels(state.graph) : null };
    const full = toDocument(shared, true);
    if (documentBytes(full) <= SNAPSHOT_BUDGET) return { document: full, trimmed: false };
    return { document: toDocument(shared, false), trimmed: true };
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
    setScope(document.scope);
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
    setResponse((current) => (current ? withUserLabels(current, fresh) : current));
  }, [account.me, chainId]);

  const openCanvas = useCallback(async (id: string, at?: string): Promise<boolean> => {
    try {
      const opened = await canvasApi.open(id, at);
      const document = parseDocument(opened.document);
      const print = applyDocument(document);
      if (document.graph) {
        void refreshUserLabels(document.graph.nodes.map((node) => node.address), document.chain_id).catch(() => undefined);
      }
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
    if (response) {
      void refreshUserLabels(response.nodes.map((node) => node.address)).catch(() => undefined);
    }
  }, [account, canvas, refreshUserLabels, response, restoreSession]);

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
    setResponse((current) => (current ? withoutUserLabels(current) : current));
  }, [account, detachCanvas]);

  const accountAction = useCallback((action: AccountAction) => {
    if (action === 'logout') {
      void account.logout().finally(signedOut);
      return;
    }
    if (action === 'entities') setEntityTarget(null);
    setDialog(action);
  }, [account, signedOut]);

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
      { id: 'unpin', group: 'Canvas', title: 'Unpin all nodes', run: () => graph.current?.unpinAll() },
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
        { id: 'entities', group: 'Registry', title: 'Entities', run: () => accountAction('entities') },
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
  }, [account.me, account.config?.enabled, accountAction, exportJson, frozen, monitorOpen, openPanel, setTheme, showFlow, theme]);

  const openEntity = useCallback((id: string) => {
    setEntityTarget(id);
    setDialog('entities');
  }, []);

  const openCluster = useCallback((id: string) => {
    setClusterTarget(id);
    setDialog('cluster');
  }, []);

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

  const selectedNode = selectedId ? (model.byId.get(selectedId) ?? null) : null;
  const selectedLink = selectedLinkId ? (model.links.find((link) => link.id === selectedLinkId) ?? null) : null;
  const hasGraph = model.nodes.length > 0;

  const inspectorOpen = !!selectedNode || selectedIds.size > 1 || !!selectedLink || inspectorKept || pinned.includes('inspector');
  const openWindows: string[] = [
    ...openPanels,
    ...(inspectorOpen ? ['inspector'] : []),
    ...(monitorOpen ? ['monitor'] : []),
    ...(hasGraph && sheetOpen ? ['transactions'] : []),
  ];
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
    ['ellipse', 'Ellipse', <IconEllipse key="ellipse" />, 'O'],
    ['pencil', 'Pencil', <IconPencil key="pencil" />, 'P'],
  ];
  const labelCycle: Record<LabelMode, LabelMode> = { auto: 'all', all: 'none', none: 'auto' };
  const labelTitle: Record<LabelMode, string> = { auto: 'Labels: automatic', all: 'Labels: always on', none: 'Labels: off' };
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
  const railGroups: RailGroup[] = [
    {
      id: 'investigate',
      label: 'Investigate',
      icon: <IconSearch />,
      active: openPanels.includes('addresses') || openPanels.includes('advanced') || openPanels.includes('timeline') || openPanels.includes('filters') || openPanels.includes('groups'),
      badge: filterActivity.activeFilterCount + groups.length + (removedNodeIds.size > 0 || hiddenTxs.size > 0 ? 1 : 0),
      items: [
        panelItem('addresses', 'Addresses', <IconSearch />),
        panelItem('advanced', 'Block range', <IconFit />),
        panelItem('timeline', 'Show blocks', <IconTimeline />),
        panelItem('filters', 'Filters', <IconFilter />, { badge: filterActivity.activeFilterCount }),
        panelItem('groups', 'Groups & hidden', <IconGroups />, { badge: groups.length + (removedNodeIds.size > 0 || hiddenTxs.size > 0 ? 1 : 0) }),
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
      active: openPanels.includes('focus') || openPanels.includes('legend') || openPanels.includes('stats') || openPanels.includes('tls'),
      items: [
        { id: 'zoom-in', label: 'Zoom in', icon: <IconZoomIn />, keys: hotkeyLabel('zoom-in'), disabled: !hasGraph, onClick: () => graph.current?.zoomBy(1.35) },
        { id: 'zoom-out', label: 'Zoom out', icon: <IconZoomOut />, keys: hotkeyLabel('zoom-out'), disabled: !hasGraph, onClick: () => graph.current?.zoomBy(1 / 1.35) },
        { id: 'fit', label: 'Fit to view', icon: <IconFit />, keys: 'F', disabled: !hasGraph, onClick: () => graph.current?.fit() },
        'separator',
        { id: 'freeze', label: frozen ? 'Resume layout' : 'Freeze layout', icon: <IconFreeze />, keys: 'Space', active: frozen, disabled: !hasGraph, onClick: () => setFrozen(!frozen) },
        { id: 'unpin', label: 'Unpin dragged nodes', icon: <IconUnpin />, keys: hotkeyLabel('unpin'), disabled: !hasGraph, onClick: () => graph.current?.unpinAll() },
        'separator',
        { id: 'flow', label: showFlow ? 'Hide flow animation' : 'Show flow animation', icon: <IconFlow />, keys: hotkeyLabel('flow'), active: showFlow, disabled: !hasGraph, onClick: () => setShowFlow(!showFlow) },
        { id: 'labels', label: labelTitle[labelMode], icon: <IconLabels />, keys: hotkeyLabel('labels'), active: labelMode === 'all', disabled: !hasGraph, onClick: () => setLabelMode(labelCycle[labelMode]) },
        ...(chainFamily() === 'tron'
          ? [{ id: 'address-form', label: addressForm === 'hex' ? 'Addresses: hex, switch to base58' : 'Addresses: base58, switch to hex', icon: <span className="font-mono-ui text-[11px] font-semibold">{addressForm === 'hex' ? '0x' : 'T'}</span>, active: addressForm === 'hex', onClick: () => setAddressForm(addressForm === 'hex' ? 'auto' : 'hex') } as RailEntry]
          : []),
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
        { id: 'png', label: 'Export PNG', icon: <IconDownload />, keys: hotkeyLabel('export-png'), disabled: !hasGraph, onClick: () => graph.current?.exportPng('ledgerscope.png') },
        { id: 'json', label: 'Export JSON', icon: <IconJson />, keys: hotkeyLabel('export-json'), disabled: !hasGraph, onClick: exportJson },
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
            ? []
            : [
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
            { id: 'entities', label: 'Entities', icon: <IconBuilding />, keys: hotkeyLabel('entities'), onClick: () => accountAction('entities') },
            { id: 'claims', label: 'Review queue', icon: <IconInbox />, keys: hotkeyLabel('claims'), onClick: () => accountAction('claims') },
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
      addressesForm={panel === 'addresses' && (
        <AddressForm
          chain={chain}
          roots={roots}
          maxRoots={limits.maxRoots}
          scope={scope}
          onScopeChange={setScope}
          onSubmit={submitFromTopBar}
          loading={loading || buildingFromId !== null}
        />
      )}
      ipLinks={tlsLinks.byAddress}
      groupsPanel={panel === 'groups' && (
        <GroupsPanel
          groups={groups}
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
          scannable={[...selectedIds].filter((id) => !roots.some((root) => root.address === id)).length}
          fadedCount={[...selectedIds].filter((id) => dimmed.has(id)).length}
          onSignIn={() => setDialog('auth')}
          onOpenEntity={openEntity}
          onOpenCluster={openCluster}
          onRegistryChanged={(address, info) => setResponse((current) => (
            current ? withRegistryLabel(current, address, info) : current
          ))}
          onLabelsChanged={(fresh) => setResponse((current) => (current ? withUserLabels(current, fresh) : current))}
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
          onRemove={removeSelected}
          onClear={clearSelection}
        />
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
          actionsSlot={(
            <div className="mt-2 grid gap-1.5 border-t border-hairline pt-2">
              <GroupPicker groups={groups} onPick={(target) => groupItems(target, [selectedNode.id], [])} />
              <Button variant="ghost" className="px-2" title="Ctrl+Click on the canvas does the same" onClick={() => select(selectedNode.id, 'neighborhood')}>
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
                onOpenCluster={openCluster}
                onChanged={(address, info) => setResponse((current) => (
                  current ? withRegistryLabel(current, address, info) : current
                ))}
              />
              <NodeLabels
                me={account.me}
                chainId={chainId}
                address={selectedNode.id}
                readOnly={publicView}
                onSignIn={() => setDialog('auth')}
                onChanged={(address, labels) => setResponse((current) => (
                  current ? withUserLabels(current, new Map([[address.toLowerCase(), labels]])) : current
                ))}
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

  const dockWindows: DockWindow[] = [
    ...WORKSPACE_PANELS.map((panel): DockWindow => ({
      id: panel,
      title: WORKSPACE_TITLES[panel],
      icon: WORKSPACE_ICONS[panel],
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
    ['flow', hasGraph ? () => setShowFlow(!showFlow) : undefined],
    ['labels', hasGraph ? cycleLabels : undefined],
    ['theme', () => setTheme(theme === 'dark' ? 'light' : 'dark')],
    ['panels-toggle', () => dockStore.dispatch({ type: 'toggleAll', ids: openWindows })],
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
        <GraphCanvas
          model={model}
          palette={palette}
          selectedId={selectedId}
          selectedIds={selectedIds}
          selectedLinkId={selectedLinkId}
          nodeLabels={nodeLabels}
          annotationTool={annotationTool}
          annotations={annotations}
          onAnnotationsChange={changeAnnotations}
          annotationStyle={annotationStyle}
          searchMatches={searchMatches}
          deanon={tlsLinks.score}
          ipLinks={tlsLinks.byAddress}
          labelMode={labelMode}
          showGrid
          showFlow={showFlow}
          frozen={frozen}
          incrementalLayoutVersion={incrementalLayoutVersion}
          restoredLayoutVersion={restoredLayoutVersion}
          groups={groups}
          fade={fade}
          onSelect={select}
          onSelectLink={selectLink}
          onSelectMany={selectMany}
          handle={graph}
        />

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
            onConfirm={() => void run(true).then(refreshCoverage)}
            onCancel={() => setPending(null)}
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

        {!loading && !error && !pending && !hasGraph && (
          <div className="pointer-events-none absolute bottom-[var(--sheet-h)] left-[var(--investigation-w)] right-0 top-0 z-11 grid place-content-center p-6 text-center">
            <div className="grid max-w-[420px] justify-items-center gap-2 px-6 py-[22px]">
              <h2 className="m-0 text-base font-semibold">Start an investigation</h2>
              <p className="m-0 text-[13px] text-text-secondary">Add an address to put it on the canvas.</p>
              <Button variant="primary" className="pointer-events-auto mt-1" onClick={() => openPanel('addresses')}>Add addresses</Button>
              <p className="m-0 text-xs text-text-muted">Explore transfers, counterparties and transaction paths.</p>
              <div className="mt-2 text-[11px] text-text-muted"><Kbd>/</Kbd> filters · <Kbd>f</Kbd> fit · <Kbd>space</Kbd> freeze · <Kbd>?</Kbd> selection keys</div>
            </div>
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
      {dialog === 'entities' && account.me && (
        <EntitiesDialog
          key={entityTarget ?? 'list'}
          me={account.me}
          chains={chains}
          initialEntity={entityTarget}
          onFocusAddress={focusRegistryAddress}
          onOpenCluster={openCluster}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'cluster' && account.me && clusterTarget && (
        <ClusterDialog
          key={clusterTarget}
          id={clusterTarget}
          chains={chains}
          onFocusAddress={focusRegistryAddress}
          onOpen={openCluster}
          onChanged={() => undefined}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'claims' && account.me && (
        <ClaimsDialog me={account.me} onOpenEntity={openEntity} onClose={() => setDialog(null)} />
      )}
      {dialog === 'registry' && account.me && (
        <RegistrySettingsDialog me={account.me} onClose={() => setDialog(null)} />
      )}
      {dialog === 'info' && account.me && (
        <InfoDialog onClose={() => setDialog(null)} />
      )}
      {dialog === 'rpc' && account.me && (
        <RpcNodesDialog chains={chains} chainId={chainId} onClose={() => setDialog(null)} />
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
