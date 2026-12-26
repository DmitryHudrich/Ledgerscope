import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';

import { edgeLabel } from '../../api/edges';
import { fetchRawPage, type RawRow } from '../../api/raw';
import type { ChainInfo, GraphEdge, GraphResponse } from '../../api/types';
import { GraphCanvas, type GraphHandle } from '../../graph/GraphCanvas';
import type { SceneFade } from '../../graph/draw';
import { txKey, type HoverBus } from '../../graph/hoverBus';
import type { GraphGroup } from '../../lib/groups';
import type { SelectMode } from '../../lib/selection';
import { DEFAULT_ANNOTATION_STYLE, type Annotation } from '../../graph/annotations';
import { DEFAULT_FILTERS, buildGraph, positionsOf, withoutNodes, type GraphLink, type GraphModel, type NodePosition } from '../../graph/model';
import { formatCount, formatUnits, shortHash } from '../../lib/format';
import { addressName, useLabelDisplay } from '../../lib/labelDisplay';
import type { VizPalette } from '../../lib/theme';
import type { LabelMode } from '../../graph/draw';
import { CopyAddress } from '../CopyAddress';
import { ExternalLinks } from '../ExternalLinks';
import { FormError, errorText } from '../Modal';
import { BlockHash } from './BlockHash';
import { Badge, Button, cx, focusRing } from '../ui';
import { WARNING_TONE } from '../WarningTags';
import { native, summarize, type Summary } from './fields';
import { readLayout, restoredPositions, useLayoutWriter } from '../../lib/layoutStore';

interface Props {
  chainId: number | null;
  palette: VizPalette;
  labelMode: LabelMode;
  showFlow: boolean;
  showTransfers: boolean;
  splitOutlines: boolean;
  nodeColors: ReadonlyMap<string, readonly string[]> | null;
  hashes: string[];
  scopeLabel: string | null;
  decoded: GraphModel;
  nodeLabels: Map<string, string>;
  onOpenTx: (tx: { tx_hash: string; block_number: number }) => void;
  mirror: Mirror;
  details: boolean;
  onSettings: () => void;
  onInspect: () => void;
  onModel: (ids: RawIds) => void;
  onCenter: (id: string) => void;
  handle: RefObject<GraphHandle | null>;
  detailsHosts: readonly HTMLElement[];
  cameraKey?: string;
  chain: ChainInfo | null;
}

export interface RawIds {
  nodes: ReadonlySet<string>;
  links: ReadonlySet<string>;
}

export interface Mirror {
  shown: GraphModel;
  selectedIds: Set<string>;
  selectedLinkIds: Set<string>;
  marked: { nodes: Set<string>; links: Set<string> } | null;
  searchMatches: Set<string>;
  groups: GraphGroup[];
  removed: Set<string>;
  hoverBus: HoverBus;
  resolveFocus: (id: string) => readonly string[];
  fadeFor: (model: GraphModel, selected: Set<string>, links: Set<string>, marked: Set<string>) => SceneFade | null;
  onSelect: (id: string | null, mode?: SelectMode) => void;
  onSelectLink: (id: string | null, mode?: SelectMode) => void;
  onSelectMany: (ids: Set<string>, mode?: SelectMode) => void;
}

interface Parsed {
  row: RawRow;
  summary: Summary;
  created: string | null;
}

const CHUNK = 500;
const MAX_TXS = 2000;
const SHOWN = 100;
const CAMERA_KEY = 'ledgerscope.rawgraph.camera';
const NO_ANNOTATIONS: Annotation[] = [];
const ignore = () => undefined;
const LAYOUTS = new Map<number, Map<string, NodePosition>>();

function recall(chainId: number): Map<string, NodePosition> {
  const known = LAYOUTS.get(chainId);
  if (known) return known;
  const saved = restoredPositions(readLayout(`rawgraph:${chainId}`)?.positions ?? new Map());
  if (saved.size > 0) LAYOUTS.set(chainId, saved);
  return saved;
}

function remember(chainId: number, model: GraphModel): Map<string, NodePosition> {
  const stored = recall(chainId);
  for (const [id, position] of positionsOf(model)) stored.set(id, position);
  LAYOUTS.set(chainId, stored);
  return stored;
}

function createdBy(receipt: unknown): string | null {
  if (receipt === null || typeof receipt !== 'object') return null;
  const address = (receipt as Record<string, unknown>).contractAddress;
  return typeof address === 'string' && /^0x[0-9a-f]{40}$/i.test(address) ? address.toLowerCase() : null;
}

function edgeOf({ row, summary, created }: Parsed): GraphEdge | null {
  const { from, to } = summary;
  if (!from) return null;
  const meta = { tx_hash: `0x${row.tx_hash}`, block_number: row.block_number, timestamp: row.timestamp, succeeded: summary.ok ?? true };
  const amount = (summary.value ?? 0n).toString();
  if (summary.asset && to) {
    return { ...meta, kind: 'asset_transfer', asset_id: summary.asset.id, symbol: `TRC10 ${summary.asset.id}`, decimals: 0, from, to, amount: summary.asset.amount.toString() };
  }
  if (!to) return created ? { ...meta, kind: 'contract_deployment', deployer: from, contract_address: created } : null;
  if (amount === '0' && summary.input !== '—') {
    return { ...meta, kind: 'contract_interaction', interactor: from, contract_address: to, action: { kind: 'other' } };
  }
  return { ...meta, kind: 'native_transfer', from, to, amount };
}

function rawModel(parsed: Parsed[], roots: ReadonlySet<string>, previous?: Map<string, NodePosition>): GraphModel {
  const edges = parsed.flatMap((item) => edgeOf(item) ?? []);
  const addresses = new Set<string>();
  for (const edge of edges) {
    if (edge.kind === 'native_transfer' || edge.kind === 'asset_transfer') addresses.add(edge.from).add(edge.to);
    if (edge.kind === 'contract_interaction') addresses.add(edge.interactor).add(edge.contract_address);
    if (edge.kind === 'contract_deployment') addresses.add(edge.deployer).add(edge.contract_address);
  }
  const blocks = edges.map((edge) => edge.block_number);
  const from = blocks.reduce((low, block) => Math.min(low, block), blocks[0] ?? 0);
  const to = blocks.reduce((high, block) => Math.max(high, block), 0);
  const response: GraphResponse = {
    nodes: [...addresses].map((address) => ({ address, labels: [], depth: 0, root: roots.has(address), expanded: true })),
    edges,
    span: { from_block: from, to_block: to, block_count: to - from + 1 },
    filled_from_rpc: [],
    truncated: false,
  };
  return buildGraph(response, DEFAULT_FILTERS, previous);
}

interface Reading {
  title: string;
  from: string | null;
  to: string | null;
  amount: string | null;
  via: string | null;
}

function units(amount: string, decimals: number | null, symbol: string): string {
  return `${formatUnits(BigInt(amount), decimals)} ${symbol}`;
}

function reading(edge: GraphEdge): Reading {
  switch (edge.kind) {
    case 'native_transfer':
      return { title: edge.inner ? edgeLabel(edge) : 'Native transfer', from: edge.from, to: edge.to, amount: native(BigInt(edge.amount)), via: null };
    case 'asset_transfer':
      return { title: 'Asset transfer', from: edge.from, to: edge.to, amount: units(edge.amount, edge.decimals, edge.symbol), via: null };
    case 'system_action':
      return { title: edgeLabel(edge), from: edge.from, to: edge.to, amount: native(BigInt(edge.amount)), via: null };
    case 'swap_leg':
      return { title: 'Swap', from: edge.from, to: edge.to, amount: units(edge.amount, edge.decimals, edge.symbol), via: null };
    case 'contract_deployment':
      return { title: 'Contract deployment', from: edge.deployer, to: edge.contract_address, amount: null, via: null };
    case 'contract_interaction': {
      const action = edge.action;
      if (action.kind === 'erc20_transfer') {
        return { title: 'Token transfer', from: action.from, to: action.to, amount: units(action.amount, action.decimals, action.token_name), via: action.token };
      }
      if (action.kind === 'swap') {
        return {
          title: `Swap · ${action.protocol}`,
          from: edge.interactor,
          to: action.pool,
          amount: `${units(action.amount_in, action.decimals_in, action.symbol_in)} → ${units(action.amount_out, action.decimals_out, action.symbol_out)}`,
          via: edge.contract_address,
        };
      }
      if (action.kind === 'approval') {
        const amount = action.unlimited ? null : units(action.amount, action.decimals, action.token_name);
        return { title: edgeLabel(edge), from: action.owner, to: action.spender, amount, via: action.token };
      }
      return { title: 'Contract call', from: edge.interactor, to: edge.contract_address, amount: null, via: null };
    }
    case 'protocol':
      return { title: 'Protocol', from: null, to: null, amount: null, via: null };
  }
}

function sharing(links: GraphLink[], txs: ReadonlySet<string>): GraphLink[] {
  return links.filter((link) => link.txs.some((tx) => txs.has(txKey(tx.tx_hash))));
}

function txsOf(links: GraphLink[]): Set<string> {
  return new Set(links.flatMap((link) => link.txs.map((tx) => txKey(tx.tx_hash))));
}

function translate(ids: ReadonlySet<string>, from: GraphLink[], to: GraphLink[]): Set<string> {
  if (ids.size === 0) return new Set();
  const txs = txsOf(from.filter((link) => ids.has(link.id)));
  return new Set([...to.filter((link) => ids.has(link.id)), ...sharing(to, txs)].map((link) => link.id));
}

function Address({ value, onPick, chain }: { value: string | null; onPick: (address: string) => void; chain?: ChainInfo | null }) {
  if (!value) return <>—</>;
  const id = value.toLowerCase();
  return (
    <span className="inline-flex items-center gap-0.5">
      <button type="button" className={cx('cursor-pointer border-0 bg-transparent p-0 font-inherit text-accent hover:underline', focusRing)} title={value} onClick={() => onPick(id)}>
        {addressName(value, 6, 4)}
      </button>
      <CopyAddress address={value} />
      {chain && <ExternalLinks chain={chain} value={id} />}
    </span>
  );
}

export function RawGraphPanel({ chainId, palette, labelMode, showFlow, showTransfers, splitOutlines, nodeColors, hashes, scopeLabel, decoded, nodeLabels, onOpenTx, mirror, details, onSettings, onInspect, onModel, onCenter, handle, detailsHosts, cameraKey = CAMERA_KEY, chain }: Props) {
  const [rows, setRows] = useState<RawRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  useLabelDisplay();

  const asked = hashes.slice(0, MAX_TXS);
  const askedKey = asked.join();

  useEffect(() => {
    setRows([]);
  }, [chainId]);

  useEffect(() => {
    if (chainId === null) return;
    if (asked.length === 0) {
      setRows([]);
      setLoading(false);
      return;
    }
    const controller = new AbortController();
    setLoading(true);
    setError(null);
    void (async () => {
      try {
        const found: RawRow[] = [];
        for (let start = 0; start < asked.length; start += CHUNK) {
          const page = await fetchRawPage(chainId, { address: '', fromBlock: '', toBlock: '', hashes: asked.slice(start, start + CHUNK), limit: CHUNK, offset: 0 }, controller.signal);
          found.push(...page.rows);
        }
        if (!controller.signal.aborted) setRows(found);
      } catch (cause) {
        if (!controller.signal.aborted) setError(errorText(cause));
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    })();
    return () => controller.abort();
  }, [chainId, askedKey, revision]);

  const parsed = useMemo(() => rows.map((row) => ({ row, summary: summarize(row.tx, row.receipt), created: createdBy(row.receipt) })), [rows]);
  const rootKey = decoded.nodes.filter((node) => node.root).map((node) => node.id).sort().join();
  const roots = useMemo(() => new Set(rootKey.split(',')), [rootKey]);
  const last = useRef<{ chainId: number; model: GraphModel } | null>(null);
  const model = useMemo(() => {
    const id = chainId ?? 0;
    const previous = last.current?.chainId === id ? remember(id, last.current.model) : recall(id);
    return rawModel(parsed, roots, previous);
  }, [parsed, roots]);
  useLayoutEffect(() => {
    last.current = { chainId: chainId ?? 0, model };
  }, [model]);
  useLayoutWriter(() => (last.current ? [{ scope: `rawgraph:${last.current.chainId}`, nodes: last.current.model.byId }] : []));
  useEffect(() => () => {
    if (last.current) remember(last.current.chainId, last.current.model);
  }, []);
  const byHash = useMemo(() => new Map(parsed.map((item) => [item.row.tx_hash, item])), [parsed]);
  const readings = useMemo(() => {
    const found = new Map<string, { edges: GraphEdge[]; link: GraphLink }>();
    for (const link of decoded.links) {
      for (const edge of link.txs) {
        const entry = found.get(txKey(edge.tx_hash));
        if (entry) entry.edges.push(edge);
        else found.set(txKey(edge.tx_hash), { edges: [edge], link });
      }
    }
    return found;
  }, [decoded]);

  const view = useMemo(() => withoutNodes(model, mirror.removed), [model, mirror.removed]);
  useEffect(() => {
    onModel({ nodes: new Set(model.nodes.map((node) => node.id)), links: new Set(model.links.map((link) => link.id)) });
  }, [model, onModel]);
  useEffect(() => () => onModel({ nodes: new Set(), links: new Set() }), [onModel]);

  const selectedIds = useMemo(() => new Set([...mirror.selectedIds]
    .flatMap((id) => (view.byId.has(id) ? [id] : mirror.resolveFocus(id).filter((member) => view.byId.has(member))))), [mirror.selectedIds, mirror.resolveFocus, view]);
  const nodeId = selectedIds.size === 1 ? [...selectedIds][0] : null;
  const selectedLinkIds = useMemo(() => translate(mirror.selectedLinkIds, mirror.shown.links, view.links), [mirror.selectedLinkIds, mirror.shown, view]);
  const marked = useMemo(() => (mirror.marked ? { nodes: mirror.marked.nodes, links: translate(mirror.marked.links, mirror.shown.links, view.links) } : null), [mirror.marked, mirror.shown, view]);
  const fade = useMemo(() => mirror.fadeFor(view, selectedIds, selectedLinkIds, marked?.links ?? new Set()), [mirror.fadeFor, view, selectedIds, selectedLinkIds, marked]);

  const latest = useRef({ mirror, view, onInspect });
  latest.current = { mirror, view, onInspect };
  const selectNode = useCallback((id: string | null, mode?: SelectMode) => {
    latest.current.mirror.onSelect(id, mode);
    if (id !== null) latest.current.onInspect();
  }, []);
  const selectLink = useCallback((id: string | null, mode: SelectMode = 'replace') => {
    const { mirror, view, onInspect } = latest.current;
    if (id === null) {
      mirror.onSelectLink(null, mode);
      return;
    }
    const matches = sharing(mirror.shown.links, txsOf(view.links.filter((link) => link.id === id))).map((link) => link.id);
    const [first, ...rest] = matches.length > 0 ? matches : [id];
    mirror.onSelectLink(first, mode);
    for (const other of rest) mirror.onSelectLink(other, mode === 'replace' ? 'add' : mode);
    onInspect();
  }, []);
  const selectMany = useCallback((ids: Set<string>, mode?: SelectMode) => latest.current.mirror.onSelectMany(ids, mode), []);
  const pickAddress = (id: string) => {
    if (!view.byId.has(id)) return;
    selectNode(id);
    onCenter(id);
  };

  const nodes = [...selectedIds].flatMap((id) => view.byId.get(id) ?? []);
  const links = view.links.filter((link) => selectedLinkIds.has(link.id));
  const node = nodes.length === 1 && links.length === 0 ? nodes[0] : undefined;
  const chosen = [...nodes.flatMap((item) => view.linksByNode.get(item.id) ?? []), ...links];
  const picked = [...txsOf(chosen)].flatMap((hash) => byHash.get(hash) ?? []);
  const known = node ? decoded.byId.get(node.id) : undefined;

  return (
    <div className="flex h-full min-h-0 flex-col text-xs" aria-label="Raw graph">
      <header className="flex flex-wrap items-center gap-1.5 border-b border-hairline px-2.5 py-2">
        <Button className="h-7 px-2 text-xs" onClick={() => setRevision((value) => value + 1)}>Refresh</Button>
        <Button className="h-7 px-2 text-xs" onClick={() => handle.current?.fit()}>Fit to view</Button>
        <Button className="h-7 px-2 text-xs" onClick={onSettings}>View settings</Button>
        {scopeLabel && <Badge>{scopeLabel}</Badge>}
        <span className="ml-auto flex items-center gap-1.5">
          <Badge>{`${formatCount(rows.length)} / ${formatCount(hashes.length)} tx`}</Badge>
          {loading && <span className="size-3 animate-spin rounded-full border border-hairline-strong border-t-accent" role="status" aria-label="Loading…" />}
        </span>
      </header>
      <FormError message={error} />
      {!loading && rows.length < asked.length && (
        <p className="m-0 border-b border-hairline px-2.5 py-1.5 text-text-muted">{`${formatCount(asked.length - rows.length)} transactions have no raw data yet.`}</p>
      )}
      <div className="flex min-h-0 flex-1">
        <div className="relative min-h-0 min-w-0 flex-1">
          <GraphCanvas
            model={view}
            palette={palette}
            selectedId={nodeId}
            selectedIds={selectedIds}
            selectedLinkIds={selectedLinkIds}
            marked={marked}
            fade={fade}
            groups={mirror.groups}
            hoverBus={mirror.hoverBus}
            resolveFocus={mirror.resolveFocus}
            nodeLabels={nodeLabels}
            annotationTool="select"
            annotations={NO_ANNOTATIONS}
            onAnnotationsChange={ignore}
            annotationStyle={DEFAULT_ANNOTATION_STYLE}
            searchMatches={mirror.searchMatches}
            labelMode={labelMode}
            showGrid
            showFlow={showFlow}
            showTransfers={showTransfers}
            nodeColors={nodeColors}
            splitOutlines={splitOutlines}
            frozen={false}
            incrementalLayoutVersion={0}
            onSelect={selectNode}
            onSelectLink={selectLink}
            onSelectMany={selectMany}
            cameraKey={cameraKey}
            handle={handle}
          />
        </div>
      </div>
      {details && detailsHosts.map((host, index) => createPortal(
        nodes.length > 0 || links.length > 0 ? (
          <div className="text-xs">
            <header className="grid gap-1 border-b border-hairline px-2.5 py-2">
              <div className="grid gap-1 font-mono-ui text-[11.5px]">
                {node ? (
                  <Address value={node.id} onPick={pickAddress} chain={chain} />
                ) : nodes.length === 0 ? (
                  links.slice(0, 5).map((link) => (
                    <div key={link.id} className="flex flex-wrap items-center gap-1.5">
                      <Address value={link.source.id} onPick={pickAddress} chain={chain} />
                      <span>→</span>
                      <Address value={link.target.id} onPick={pickAddress} chain={chain} />
                    </div>
                  ))
                ) : (
                  <span>{`${formatCount(nodes.length)} selected`}</span>
                )}
              </div>
              {known && (
                <div className="flex flex-wrap items-center gap-1">
                  <Badge>{known.kind === 'contract' ? 'Contract' : 'Wallet'}</Badge>
                  {known.systemLabels.map((label) => <Badge key={`${label.source}:${label.value}`} className={label.warning ? WARNING_TONE : undefined}>{`${label.value} · ${label.source}`}</Badge>)}
                  {known.tags.map((tag) => <Badge key={`${tag.key}:${tag.source.kind}:${tag.source.name}`}>{`${tag.key} · ${tag.source.kind} ${tag.source.name}`}</Badge>)}
                </div>
              )}
            </header>
            {picked.slice(0, SHOWN).map(({ row, summary }) => {
              const entry = readings.get(row.tx_hash);
              const tags = entry?.link.tags.filter((tag) => txKey(tag.subject) === row.tx_hash) ?? [];
              const hash = chain?.family === 'tron' ? row.tx_hash : `0x${row.tx_hash}`;
              return (
                <article key={row.tx_hash} className="grid gap-1.5 border-b border-hairline px-2.5 py-2">
                  <div className="flex items-center gap-2">
                    <button type="button" className={cx('cursor-pointer border-0 bg-transparent p-0 font-mono-ui text-[11.5px] text-accent hover:underline', focusRing)} onClick={() => onOpenTx({ tx_hash: `0x${row.tx_hash}`, block_number: row.block_number })} data-no-i18n>
                      {shortHash(hash)}
                    </button>
                    <CopyAddress address={hash} className="-ml-1.5" />
                    <span className="-ml-1.5 inline-flex"><ExternalLinks chain={chain} value={hash} kind="tx" /></span>
                    <span className="tabular-nums text-text-muted" data-no-i18n>{formatCount(row.block_number)}</span>
                    {summary.ok === false && <span className="text-critical">reverted</span>}
                  </div>
                  <div className="grid grid-cols-[64px_1fr] gap-x-2">
                    <span className="text-text-muted">Block hash</span>
                    <BlockHash chainId={chainId ?? 0} row={row} />
                    <span className="text-text-muted">Raw</span>
                    <span className="min-w-0 break-words" data-no-i18n>
                      <Address value={summary.from} onPick={pickAddress} /> → <Address value={summary.to} onPick={pickAddress} />
                      {summary.value !== null && <span className="tabular-nums"> · {native(summary.value)}</span>}
                      {summary.asset && <span className="tabular-nums"> · {summary.asset.amount.toString()} TRC10 {summary.asset.id}</span>}
                      {summary.input !== '—' && <span className="font-mono-ui text-[11px] text-text-muted"> · {summary.input}</span>}
                    </span>
                    <span className="text-text-muted">Decoded</span>
                    <span className="grid min-w-0 gap-1">
                      {entry ? entry.edges.map((edge, index) => {
                        const read = reading(edge);
                        return (
                          <span key={index} className="min-w-0 break-words">
                            <strong className="font-semibold">{read.title}</strong>{' '}
                            {read.from && <><Address value={read.from} onPick={pickAddress} /> → <Address value={read.to} onPick={pickAddress} /></>}
                            {read.amount && <span className="tabular-nums" data-no-i18n> · {read.amount}</span>}
                            {read.via && <span className="text-text-muted" data-no-i18n> · via {addressName(read.via, 6, 4)}</span>}
                          </span>
                        );
                      }) : <span className="text-text-muted">Not on the decoded graph</span>}
                      {tags.map((tag) => <span key={`${tag.key}:${tag.source.name}`}><Badge>{`${tag.key} · ${tag.source.kind} ${tag.source.name}`}</Badge></span>)}
                    </span>
                  </div>
                </article>
              );
            })}
            {picked.length > SHOWN && <p className="m-0 px-2.5 py-2 text-text-muted">{`${formatCount(picked.length - SHOWN)} more`}</p>}
          </div>
        ) : (
          <p className="m-0 p-3 text-xs text-text-muted">{loading ? 'Loading…' : 'Nothing in the raw data for this selection.'}</p>
        ),
        host,
        `details-${index}`,
      ))}
    </div>
  );
}
