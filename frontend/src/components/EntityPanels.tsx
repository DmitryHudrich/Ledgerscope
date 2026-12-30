import { useMemo, useState } from 'react';

import { edgeEndpoints, edgeTransfer } from '../api/edges';
import { isBridgePlace } from '../lib/place';
import {
  registryApi,
  type GraphEntity,
  type Interplay,
  type InterplayFinding,
  type InterplayScan,
  type InterplaySignal,
  type InterplayTransfer,
  type LinkDismissal,
  type LinkSuggestion,
  type Provenance,
  type RelationKind,
} from '../api/registry';
import { RpcConfirmationRequired } from '../api/client';
import type { GraphEdge } from '../api/types';
import { groupStats } from '../lib/groups';
import { IconArrow, IconEye, IconEyeOff, IconHighlight, IconOutline, IconSameValue } from './Icons';
import { parseAddressInput } from '../lib/chain';
import { formatCount, formatTimestamp, formatUnits, shortAddress } from '../lib/format';
import type { GraphEntitiesState } from '../lib/useGraphEntities';
import { CopyAddress } from './CopyAddress';
import { errorText } from './Modal';
import { Badge, Button, Checkbox, Input, PanelSection, PanelTitle, cx } from './ui';
import { addressName } from '../lib/labelDisplay';
import { oneOf, useStored, useStoredSet } from '../lib/stored';

const MAX_TRANSFERS = 50_000;

const SIGNAL_TITLE: Record<InterplaySignal, string> = {
  forwarder: 'Forwarding',
  round_trip: 'Round trip',
  recurring: 'Recurring payments',
  layered: 'Layering',
  shared_funder: 'Shared funder',
  shared_deposit: 'Shared deposit address',
  shared_gas: 'Shared energy lender',
  peel_chain: 'Peel chain',
  split_gather: 'Split and gathered',
  synchronized: 'Moves in step',
};

const RISK_TONE: Record<string, string> = {
  none: 'text-text-muted',
  low: 'text-good',
  medium: 'text-series-focus',
  high: 'text-critical',
  severe: 'text-critical font-semibold',
};

function addressId(raw: string): string {
  return parseAddressInput(raw) ?? raw.toLowerCase();
}

function provenanceText(provenance: Provenance): string {
  const confidence = Math.round(provenance.confidence * 100);
  return `${provenance.source_kind}:${provenance.source_name} · ${provenance.method.replace(/_/g, ' ')} · ${confidence}%`;
}

function ProvenanceLine({ provenance }: { provenance: Provenance }) {
  return (
    <span className="text-[10px] text-text-muted" title={provenance.evidence || undefined}>
      {provenanceText(provenance)}
    </span>
  );
}

interface EntitiesProps {
  state: GraphEntitiesState;
  edges: GraphEdge[];
  outlines: boolean;
  onToggleOutlines: () => void;
  outlinedEntities: Set<string>;
  onToggleEntityOutline: (entityId: string) => void;
  plainEntities: Set<string>;
  onTogglePlain: (entityId: string) => void;
  hiddenEntities: Set<string>;
  onToggleHidden: (entityId: string) => void;
  onCanvas: Set<string>;
  signedIn: boolean;
  onHighlight: (ids: string[]) => void;
  onUnhighlight: (ids: string[]) => void;
  isHighlighted: (ids: string[]) => boolean;
  valueAddresses: (field: string, value: string) => string[];
  onOpen: (entityId: string) => void;
  onCenter: (id: string) => void;
}

export function EntitiesPanel({ state, edges, outlines, onToggleOutlines, outlinedEntities, onToggleEntityOutline, plainEntities, onTogglePlain, hiddenEntities, onToggleHidden, onCanvas, signedIn, onHighlight, onUnhighlight, isHighlighted, valueAddresses, onOpen, onCenter }: EntitiesProps) {
  const [query, setQuery] = useState('');
  const [expanded, setExpanded] = useStoredSet('entities.expanded');
  const entities = state.data?.entities ?? [];
  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const list = needle
      ? entities.filter((graph) => graph.entity.name.toLowerCase().includes(needle)
        || graph.entity.aliases.some((alias) => alias.toLowerCase().includes(needle))
        || graph.facts.some((fact) => (fact.value ?? '').toLowerCase().includes(needle))
        || graph.members.some((member) => member.address.toLowerCase().includes(needle)))
      : entities;
    return [...list].sort((a, b) => b.members.length - a.members.length || a.entity.name.localeCompare(b.entity.name));
  }, [entities, query]);

  if (!signedIn) {
    return <p className="m-0 p-4 text-xs text-text-muted">Sign in to see the registry entities behind the addresses on the canvas.</p>;
  }

  const toggle = (id: string) => setExpanded((current) => {
    const next = new Set(current);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    return next;
  });

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1.5 border-b border-hairline p-2">
        <Input className="min-w-0 flex-1" placeholder="Name, alias, field value or address" value={query} onChange={(event) => setQuery(event.target.value)} />
        <Button aria-pressed={outlines} title="Draw an outline around the addresses of every entity" onClick={onToggleOutlines}>Outlines</Button>
        <Button onClick={state.refresh} disabled={state.loading}>{state.loading ? '…' : 'Refresh'}</Button>
      </div>
      <div className="flex flex-wrap gap-x-3 gap-y-0.5 border-b border-hairline px-3 py-1.5 text-[11px] text-text-muted">
        <span>{formatCount(entities.length)} entities</span>
        <span>{formatCount(state.data?.links.length ?? 0)} data links</span>
        <span>{formatCount(state.data?.unattributed ?? 0)} addresses without an entity</span>
        {state.data?.truncated && <span className="text-series-focus">truncated</span>}
      </div>
      {state.error && <p className="m-0 px-3 py-2 text-xs text-critical">{state.error}</p>}
      <SuggestionsBox state={state} />
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {shown.length === 0 && !state.loading && (
          <p className="m-0 p-4 text-xs text-text-muted">No entity owns an address on the canvas yet.</p>
        )}
        {shown.map((graph) => (
          <EntityCard
            key={graph.entity.id}
            graph={graph}
            open={expanded.has(graph.entity.id)}
            onCanvas={onCanvas}
            edges={edges}
            hidden={hiddenEntities.has(graph.entity.id)}
            highlighted={isHighlighted(graph.members.map((member) => addressId(member.address)))}
            onUnhighlight={onUnhighlight}
            isHighlighted={isHighlighted}
            valueAddresses={valueAddresses}
            plain={plainEntities.has(graph.entity.id)}
            onTogglePlain={() => onTogglePlain(graph.entity.id)}
            outlined={!plainEntities.has(graph.entity.id) && (outlines || outlinedEntities.has(graph.entity.id))}
            onToggleOutline={() => onToggleEntityOutline(graph.entity.id)}
            onToggleHidden={() => onToggleHidden(graph.entity.id)}
            onToggle={() => toggle(graph.entity.id)}
            onHighlight={onHighlight}
            onOpen={onOpen}
            onCenter={onCenter}
          />
        ))}
      </div>
    </div>
  );
}

const SUGGESTED_KINDS: Array<[RelationKind, string]> = [
  ['associated_with', 'Associated with'],
  ['same_as', 'Same as'],
  ['alias_of', 'Alias of'],
];

function SuggestionsBox({ state }: { state: GraphEntitiesState }) {
  const [tab, setTab] = useStored<'suggested' | 'dismissed'>('entities.suggestions-tab', 'suggested', oneOf<'suggested' | 'dismissed'>(['suggested', 'dismissed']));
  const [kind, setKind] = useStored<RelationKind>('entities.suggestion-kind', 'associated_with', oneOf<RelationKind>(SUGGESTED_KINDS.map(([value]) => value)));
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const suggestions = state.data?.suggestions ?? [];
  const dismissed = state.data?.dismissed ?? [];
  if (suggestions.length === 0 && dismissed.length === 0) return null;

  const name = (id: string) => state.byId.get(id)?.entity.name ?? 'entity';
  const keyOf = (item: LinkSuggestion) => `${item.from}|${item.to}|${item.basis}`;
  const act = async (key: string, work: () => Promise<unknown>) => {
    setBusy(key);
    setError(null);
    try {
      await work();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(null);
    }
  };
  const link = (item: LinkSuggestion) => act(keyOf(item), () => registryApi.addRelation(item.from, {
    scope: { kind: 'user' },
    to_entity_id: item.to,
    kind,
    method: 'heuristic',
    source_name: 'name match',
    confidence: 0.6,
    evidence: `Same ${item.label.toLowerCase()}: ${item.value}`,
  }));
  const dismiss = (item: LinkSuggestion) => act(keyOf(item), () => registryApi.dismissSuggestion(item));
  const restore = (item: LinkDismissal) => act(item.id, () => registryApi.restoreSuggestion(item.id));
  const pair = (item: LinkSuggestion) => (
    <span className="min-w-0 truncate">
      <span className="text-text-primary">{name(item.from)}</span>
      <span className="text-text-muted"> ↔ </span>
      <span className="text-text-primary">{name(item.to)}</span>
      <span className="block truncate text-[10px] text-text-muted">{item.label}: {item.value}</span>
    </span>
  );

  return (
    <div className="border-b border-hairline">
      <div className="flex items-center gap-1 px-2 pt-1.5" role="tablist" aria-label="Link suggestions">
        <Button variant="ghost" role="tab" aria-selected={tab === 'suggested'} aria-pressed={tab === 'suggested'} className="h-5 px-1.5 text-[11px]" onClick={() => setTab('suggested')}>
          Suggested links {suggestions.length > 0 && <Badge>{suggestions.length}</Badge>}
        </Button>
        <Button variant="ghost" role="tab" aria-selected={tab === 'dismissed'} aria-pressed={tab === 'dismissed'} className="h-5 px-1.5 text-[11px] text-text-muted" onClick={() => setTab('dismissed')}>
          Dismissed {dismissed.length > 0 && <span className="tabular-nums">{dismissed.length}</span>}
        </Button>
        {tab === 'suggested' && suggestions.length > 0 && (
          <select
            className="ml-auto h-5 rounded-ui-sm border border-hairline bg-plane px-1 text-[11px]"
            aria-label="Relation to create"
            value={kind}
            onChange={(event) => setKind(event.target.value as RelationKind)}
          >
            {SUGGESTED_KINDS.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        )}
      </div>
      {error && <p className="m-0 px-3 py-1 text-[11px] text-critical">{error}</p>}
      <ul className="m-0 max-h-40 list-none overflow-y-auto p-1">
        {tab === 'suggested' && suggestions.length === 0 && <li className="px-2 py-1 text-[11px] text-text-muted">Nothing to suggest.</li>}
        {tab === 'suggested' && suggestions.map((item) => (
          <li key={keyOf(item)} className="flex items-center gap-1.5 rounded-ui-sm px-2 py-1 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
            {pair(item)}
            <Button className="ml-auto h-5 px-1.5 text-[11px]" variant="primary" disabled={busy !== null} onClick={() => void link(item)}>Link</Button>
            <Button className="h-5 px-1.5 text-[11px]" variant="ghost" disabled={busy !== null} onClick={() => void dismiss(item)}>Dismiss</Button>
          </li>
        ))}
        {tab === 'dismissed' && dismissed.length === 0 && <li className="px-2 py-1 text-[11px] text-text-muted">Nothing dismissed.</li>}
        {tab === 'dismissed' && dismissed.map((item) => (
          <li key={item.id} className="flex items-center gap-1.5 rounded-ui-sm px-2 py-1 text-xs opacity-80">
            {pair(item)}
            <Button className="ml-auto h-5 px-1.5 text-[11px]" variant="ghost" disabled={busy !== null} onClick={() => void restore(item)}>Restore</Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

interface FieldRow {
  key: string;
  label: string;
  value: string;
  provenance?: Provenance;
  field?: string;
  raw?: string | null;
}

function rowsOf(entity: GraphEntity['entity'], facts: GraphEntity['facts']): FieldRow[] {
  const rows: FieldRow[] = [];
  if (entity.aliases.length > 0) rows.push({ key: 'aliases', label: 'Aliases', value: entity.aliases.join(', ') });
  if (entity.parent) rows.push({ key: 'parent', label: 'Parent', value: entity.parent.name });
  if (entity.jurisdiction) rows.push({ key: 'jurisdiction', label: 'Jurisdiction', value: entity.jurisdiction });
  if (entity.website) rows.push({ key: 'website', label: 'Website', value: entity.website });
  for (const fact of facts) {
    rows.push({ key: fact.id, label: fact.field, value: fact.redacted ? 'hidden' : fact.value ?? '—', provenance: fact.provenance, field: fact.field, raw: fact.redacted ? null : fact.value });
  }
  return rows;
}

interface CardProps {
  graph: GraphEntity;
  open: boolean;
  onCanvas: Set<string>;
  edges: GraphEdge[];
  hidden: boolean;
  highlighted: boolean;
  onUnhighlight: (ids: string[]) => void;
  isHighlighted: (ids: string[]) => boolean;
  valueAddresses: (field: string, value: string) => string[];
  plain: boolean;
  onTogglePlain: () => void;
  outlined: boolean;
  onToggleOutline: () => void;
  onToggleHidden: () => void;
  onToggle: () => void;
  onHighlight: (ids: string[]) => void;
  onOpen: (entityId: string) => void;
  onCenter: (id: string) => void;
}

function EntityCard({ graph, open, onCanvas, edges, hidden, highlighted, onUnhighlight, isHighlighted, valueAddresses, plain, onTogglePlain, outlined, onToggleOutline, onToggleHidden, onToggle, onHighlight, onOpen, onCenter }: CardProps) {
  const { entity } = graph;
  const risk = entity.risk_override ?? entity.risk;
  const members = graph.members.map((member) => ({ ...member, id: addressId(member.address) }));
  const visible = members.filter((member) => onCanvas.has(member.id));
  const shared = graph.members.filter((member) => !member.primary).length;
  const numbers = useMemo(
    () => (open ? groupStats({ id: entity.id, name: entity.name, color: '', nodes: members.map((member) => member.id), txs: [], hidden: false }, edges) : null),
    [open, entity.id, entity.name, members, edges],
  );

  return (
    <div className="border-b border-hairline">
      <div className="flex items-start gap-2 px-3 py-2">
        <button
          type="button"
          className="min-w-0 flex-1 cursor-pointer bg-transparent p-0 text-left"
          aria-expanded={open}
          onClick={onToggle}
        >
          <div className="flex items-center gap-1.5">
            <span className={cx('truncate text-[13px] font-medium text-text-primary', hidden && 'text-text-muted line-through')}>{entity.name}</span>
            {risk && risk !== 'none' && <span className={cx('text-[10px] uppercase', RISK_TONE[risk])}>{risk}</span>}
          </div>
          <div className="mt-0.5 flex flex-wrap gap-x-2 text-[11px] text-text-muted">
            <span>{entity.kind.replace('_', ' ')}</span>
            <span>{formatCount(visible.length)} on canvas</span>
            {shared > 0 && <span title="Addresses this entity shares with another one">{formatCount(shared)} shared</span>}
          </div>
        </button>
        <div className="flex shrink-0 items-center gap-1">
          <Button
            variant="ghost"
            icon
            className="size-5"
            aria-label="Open in registry"
            title="Open in registry"
            onClick={() => onOpen(entity.id)}
          >
            <IconArrow size={12} />
          </Button>
          <Button
            variant="ghost"
            icon
            className="size-5"
            aria-label="Highlight"
            aria-pressed={highlighted}
            disabled={visible.length === 0}
            title={highlighted ? 'Clear the selection of this entity' : 'Select every address of this entity on the canvas'}
            onClick={() => (highlighted ? onUnhighlight(visible.map((member) => member.id)) : onHighlight(visible.map((member) => member.id)))}
          >
            <IconHighlight size={12} />
          </Button>
          <Button
            variant="ghost"
            icon
            className="size-5"
            aria-label="Outline"
            aria-pressed={outlined}
            disabled={plain || visible.length === 0}
            title="Draw an outline around the addresses of this entity"
            onClick={onToggleOutline}
          >
            <IconOutline size={12} />
          </Button>
          <Button
            variant="ghost"
            icon
            className="size-5"
            aria-label={hidden ? `Show ${entity.name}` : `Hide ${entity.name}`}
            title={hidden ? 'Show its addresses on the canvas' : 'Hide its addresses from the canvas'}
            onClick={onToggleHidden}
          >
            {hidden ? <IconEyeOff size={12} /> : <IconEye size={12} />}
          </Button>
        </div>
      </div>
      <div className="grid gap-0">
          {(entity.categories.length > 0 || entity.aliases.length > 0 || entity.parent || entity.website || entity.jurisdiction || entity.description || graph.facts.length > 0) && (
            <PanelSection className="px-3 pt-0">
              {entity.categories.length > 0 && (
                <div className="mb-1 flex flex-wrap gap-1">
                  {entity.categories.map((category) => <Badge key={category.id}>{category.name}</Badge>)}
                </div>
              )}
              <dl className="m-0 grid gap-y-1.5 text-[11px]">
                {rowsOf(entity, graph.facts).map((row) => (
                  <div key={row.key} className="grid grid-cols-[76px_minmax(0,1fr)] items-start gap-x-3">
                    <dt className="m-0 truncate text-text-muted" title={row.label}>{row.label}</dt>
                    <dd className="m-0 grid min-w-0 gap-px break-words">
                      <span className="flex items-start gap-1">
                        <span className="min-w-0 flex-1 text-text-primary">{row.value}</span>
                        {row.field && row.raw && (() => {
                          const ids = valueAddresses(row.field, row.raw);
                          const active = isHighlighted(ids);
                          return (
                            <Button
                              variant="ghost"
                              icon
                              className="size-4 shrink-0"
                              aria-pressed={active}
                              disabled={ids.length === 0}
                              aria-label={`Select every address with the same ${row.label}`}
                              title={active ? `Clear the selection of addresses with the same ${row.label}` : `Select every address with the same ${row.label} (${ids.length})`}
                              onClick={() => (active ? onUnhighlight(ids) : onHighlight(ids))}
                            >
                              <IconSameValue size={11} />
                            </Button>
                          );
                        })()}
                      </span>
                      {row.provenance && <ProvenanceLine provenance={row.provenance} />}
                    </dd>
                  </div>
                ))}
              </dl>
              {entity.description && <p className="m-0 mt-1.5 text-[11px] text-text-secondary">{entity.description}</p>}
            </PanelSection>
          )}
      </div>
      {open && (
        <div className="grid gap-0 pb-1">
          <PanelSection className="py-1">
            <Checkbox
              checked={plain}
              title="Its addresses keep their usual colour and get no outline, whatever the view settings say"
              onChange={onTogglePlain}
            >
              Do not colour or outline on the canvas
            </Checkbox>
          </PanelSection>
          {numbers && numbers.txs > 0 && (
            <PanelSection>
              <PanelTitle>On the canvas</PanelTitle>
              <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[11px] [&_dt]:text-text-muted [&_dd]:m-0 [&_dd]:tabular-nums">
                <dt>Transactions</dt><dd>{formatCount(numbers.txs)}</dd>
                <dt>Counterparties</dt><dd>{formatCount(numbers.counterparties)}</dd>
                {numbers.failed > 0 && (<><dt>Failed</dt><dd>{formatCount(numbers.failed)}</dd></>)}
              </dl>
            </PanelSection>
          )}
          {graph.relations.length > 0 && (
            <PanelSection>
              <PanelTitle>Relations</PanelTitle>
              <ul className="m-0 grid list-none gap-1 p-0">
                {graph.relations.map((relation) => (
                  <li key={relation.id} className="grid text-[11px]">
                    <span>
                      {relation.from.name} <span className="text-text-muted">{relation.kind.replace(/_/g, ' ')}</span> {relation.to.name}
                    </span>
                    <ProvenanceLine provenance={relation.provenance} />
                  </li>
                ))}
              </ul>
            </PanelSection>
          )}
          <PanelSection>
            <PanelTitle>Addresses · {formatCount(members.length)}</PanelTitle>
            <ul className="m-0 grid list-none gap-1 p-0">
              {members.map((member) => (
                <li key={member.id} className="grid text-[11px]">
                  <span className="flex items-center gap-1">
                    <button
                      type="button"
                      className={cx('cursor-pointer bg-transparent p-0 font-mono-ui', onCanvas.has(member.id) ? 'text-accent' : 'text-text-muted')}
                      disabled={!onCanvas.has(member.id)}
                      onClick={() => onCenter(member.id)}
                    >
                      {addressName(member.id, 8, 6)}
                    </button>
                    <CopyAddress address={member.id} />
                    <span className="text-text-muted">{member.role.replace(/_/g, ' ')} · {member.path}{member.primary ? '' : ' · shared'}</span>
                  </span>
                  <ProvenanceLine provenance={member.provenance} />
                </li>
              ))}
            </ul>
          </PanelSection>
        </div>
      )}
    </div>
  );
}

interface AssetInfo {
  symbol: string;
  decimals: number | null;
}

export function interplayTransfers(edges: GraphEdge[]): { transfers: InterplayTransfer[]; assets: Map<string, AssetInfo>; truncated: boolean } {
  const transfers: InterplayTransfer[] = [];
  const assets = new Map<string, AssetInfo>();
  const arrivals = new Map<string, string>();
  for (const edge of edges) {
    if (edge.kind === 'crossing' && isBridgePlace(edge.from)) arrivals.set(edge.from.toLowerCase(), edge.to);
  }
  for (const edge of edges) {
    if (!edge.succeeded) continue;
    const transfer = edgeTransfer(edge);
    let ends = edgeEndpoints(edge);
    if (edge.kind === 'crossing' && ends) {
      const received = arrivals.get(edge.to.toLowerCase());
      ends = received === undefined ? null : { from: edge.from, to: received };
    }
    if (!transfer || !ends || transfer.amount <= 0n || isBridgePlace(ends.from) || isBridgePlace(ends.to)) continue;
    const key = transfer.key.toLowerCase();
    if (!assets.has(key)) assets.set(key, { symbol: transfer.symbol, decimals: transfer.decimals });
    if (transfers.length >= MAX_TRANSFERS) return { transfers, assets, truncated: true };
    transfers.push({
      tx_hash: edge.tx_hash,
      timestamp: edge.timestamp,
      from: ends.from,
      to: ends.to,
      asset: key,
      amount: transfer.amount.toString(),
    });
  }
  return { transfers, assets, truncated: false };
}

interface InterplayProps {
  chainId: number | null;
  edges: GraphEdge[];
  onScan: (members: string[]) => Promise<{ scan: InterplayScan; left: number }>;
  signedIn: boolean;
  entityMembers: Map<string, string[]>;
  onHighlight: (ids: string[]) => void;
}

const PROPOSE_FROM = 0.5;

export function InterplayPanel({ chainId, edges, onScan, signedIn, entityMembers, onHighlight }: InterplayProps) {
  const [report, setReport] = useState<Interplay | null>(null);
  const [assets, setAssets] = useState<Map<string, AssetInfo>>(() => new Map());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [clipped, setClipped] = useState(false);
  const [scanned, setScanned] = useState<{ transfers: number; left: number } | null>(null);
  const [proposed, setProposed] = useState<Set<string>>(() => new Set());
  const [signal, setSignal] = useStored<InterplaySignal | 'all'>('entities.interplay-signal', 'all', oneOf<InterplaySignal | 'all'>(['all', ...Object.keys(SIGNAL_TITLE) as InterplaySignal[]]));

  const names = useMemo(() => new Map((report?.entities ?? []).map((entity) => [entity.id, entity.name] as const)), [report]);
  const findings = useMemo(
    () => (report?.findings ?? []).filter((finding) => signal === 'all' || finding.signal === signal),
    [report, signal],
  );
  const counts = useMemo(() => {
    const map = new Map<InterplaySignal, number>();
    for (const finding of report?.findings ?? []) map.set(finding.signal, (map.get(finding.signal) ?? 0) + 1);
    return map;
  }, [report]);

  if (!signedIn) {
    return <p className="m-0 p-4 text-xs text-text-muted">Sign in to analyse how the registry entities on the canvas deal with each other.</p>;
  }

  const analyze = async () => {
    if (chainId === null || busy) return;
    const built = interplayTransfers(edges);
    setBusy(true);
    setError(null);
    try {
      const next = await registryApi.interplay(chainId, built.transfers);
      setReport(next);
      setAssets(built.assets);
      setClipped(built.truncated);
      setScanned(null);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const members = [...new Set([...entityMembers.values()].flat())];
  const scan = async () => {
    if (chainId === null || busy || members.length === 0) return;
    setBusy(true);
    setError(null);
    try {
      const { scan: next, left } = await onScan(members);
      setReport(next);
      setAssets(new Map(next.assets.map((asset) => [asset.key, { symbol: asset.symbol, decimals: asset.decimals }])));
      setClipped(next.graph_truncated);
      setScanned({ transfers: next.transfers, left });
    } catch (cause) {
      setError(cause instanceof RpcConfirmationRequired
        ? 'Part of the block range is not indexed yet. Fetch the block range first, then search again.'
        : errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  const findingKey = (finding: InterplayFinding) => `${finding.signal}:${finding.from}:${finding.to}:${finding.via.join(',')}`;
  const propose = async (finding: InterplayFinding) => {
    setBusy(true);
    setError(null);
    try {
      await registryApi.proposeRelation({ kind: 'user' }, {
        from_entity: finding.from,
        to_entity: finding.to,
        kind: 'associated_with',
        provenance: {
          method: 'heuristic',
          source_name: `${finding.source.name} v${finding.source.version}`,
          confidence: finding.confidence,
          evidence: `${finding.detail}; transactions: ${finding.txs.join(', ')}`,
        },
      });
      setProposed((current) => new Set(current).add(findingKey(finding)));
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const name = (id: string) => names.get(id) ?? id.slice(0, 8);
  const amount = (asset: string, raw: string) => {
    const info = assets.get(asset);
    let value: bigint;
    try {
      value = BigInt(raw);
    } catch {
      return raw;
    }
    return `${formatUnits(value, info?.decimals ?? null)} ${info?.symbol ?? shortAddress(asset)}`;
  };
  const involved = (finding: InterplayFinding) => [
    ...(entityMembers.get(finding.from) ?? []),
    ...(entityMembers.get(finding.to) ?? []),
    ...finding.via.map(addressId),
  ];

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1.5 border-b border-hairline p-2">
        <Button variant="primary" disabled={busy || chainId === null || edges.length === 0} onClick={() => void analyze()}>
          {busy ? 'Analysing…' : report ? 'Analyse again' : 'Analyse the canvas'}
        </Button>
        <Button disabled={busy || chainId === null || members.length === 0} title="Reads every indexed transfer of these entities in the block range, not only what is drawn" onClick={() => void scan()}>Search the whole range</Button>
        <span className="text-[11px] text-text-muted">
          {report ? `${formatCount(report.findings.length)} findings · ${formatCount(report.pairs.length)} flows` : 'Uses the transfers drawn on the canvas'}
        </span>
      </div>
      {error && <p className="m-0 px-3 py-2 text-xs text-critical">{error}</p>}
      {scanned && (
        <p className="m-0 px-3 py-1.5 text-[11px] text-text-muted">
          <span>{`${formatCount(scanned.transfers)} transfers read from the index`}</span>
          {scanned.left > 0 && <span className="text-series-focus"> <span>{`${formatCount(scanned.left)} addresses did not fit in one search`}</span></span>}
        </p>
      )}
      {(clipped || report?.truncated) && (
        <p className="m-0 px-3 py-1.5 text-[11px] text-series-focus">The canvas is larger than one analysis takes; some transfers or findings are left out.</p>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {report && (
          <>
            <PanelSection>
              <PanelTitle>Heuristics</PanelTitle>
              <div className="flex flex-wrap gap-1">
                <Button aria-pressed={signal === 'all'} onClick={() => setSignal('all')}>All {formatCount(report.findings.length)}</Button>
                {(Object.keys(SIGNAL_TITLE) as InterplaySignal[]).map((key) => (
                  <Button key={key} aria-pressed={signal === key} disabled={!counts.get(key)} onClick={() => setSignal(key)}>
                    {SIGNAL_TITLE[key]} {formatCount(counts.get(key) ?? 0)}
                  </Button>
                ))}
              </div>
              {findings.length === 0 && <p className="m-0 mt-2 text-xs text-text-muted">No pattern found between the entities on the canvas.</p>}
              <ul className="m-0 mt-2 grid list-none gap-2 p-0">
                {findings.map((finding, index) => (
                  <li key={`${finding.signal}:${finding.from}:${finding.to}:${finding.via.join(',')}:${index}`} className="grid gap-0.5 rounded-ui-sm border border-hairline px-2 py-1.5 text-[11px]">
                    <div className="flex items-center gap-1.5">
                      <span className="font-medium text-text-primary">{SIGNAL_TITLE[finding.signal]}</span>
                      <span className="text-text-muted">{Math.round(finding.confidence * 100)}%</span>
                      <span className="flex-1" />
                      <Button onClick={() => onHighlight(involved(finding))}>Highlight</Button>
                      {finding.confidence >= PROPOSE_FROM && (
                        <Button
                          disabled={busy || proposed.has(findingKey(finding))}
                          title="Puts the link into the review queue; nothing is linked until it is accepted"
                          onClick={() => void propose(finding)}
                        >
                          {proposed.has(findingKey(finding)) ? 'In the review queue' : 'Propose a link'}
                        </Button>
                      )}
                    </div>
                    <span>
                      {name(finding.from)} <span className="text-text-muted">{finding.directed ? '→' : '↔'}</span> {name(finding.to)}
                    </span>
                    <span className="text-text-secondary">{finding.detail}</span>
                    {finding.via.length > 0 && (
                      <span className="font-mono-ui text-text-muted">via {finding.via.map((via) => shortAddress(via)).join(', ')}</span>
                    )}
                    <span className="text-text-muted">
                      {formatCount(finding.count)} txs · {formatTimestamp(finding.first)} – {formatTimestamp(finding.last)}
                    </span>
                    <span className="text-[10px] text-text-muted">{finding.source.kind}:{finding.source.name} v{finding.source.version}</span>
                  </li>
                ))}
              </ul>
            </PanelSection>
            <PanelSection>
              <PanelTitle>Flows between entities</PanelTitle>
              {report.pairs.length === 0 ? (
                <p className="m-0 text-xs text-text-muted">No transfer goes from one entity to another.</p>
              ) : (
                <table className="w-full border-collapse text-[11px] [&_td]:border-t [&_td]:border-hairline [&_td]:py-1 [&_th]:pb-1 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-medium [&_th]:uppercase [&_th]:text-text-muted [&_.num]:text-right [&_.num]:tabular-nums">
                  <thead>
                    <tr><th>From</th><th>To</th><th className="num">Amount</th><th className="num">Txs</th></tr>
                  </thead>
                  <tbody>
                    {report.pairs.map((pair) => (
                      <tr
                        key={`${pair.from}:${pair.to}:${pair.asset}`}
                        className="cursor-pointer hover:bg-[color-mix(in_srgb,var(--accent)_6%,transparent)]"
                        title={`${formatTimestamp(pair.first)} – ${formatTimestamp(pair.last)}`}
                        onClick={() => onHighlight([...(entityMembers.get(pair.from) ?? []), ...(entityMembers.get(pair.to) ?? [])])}
                      >
                        <td className="max-w-[90px] truncate">{name(pair.from)}</td>
                        <td className="max-w-[90px] truncate">{name(pair.to)}</td>
                        <td className="num">{amount(pair.asset, pair.amount)}</td>
                        <td className="num">{formatCount(pair.count)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </PanelSection>
          </>
        )}
      </div>
    </div>
  );
}
