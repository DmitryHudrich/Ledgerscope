import { useMemo, useState, type ReactNode } from 'react';

import type { GraphRoot } from '../api/types';
import type { IpWalletLink } from '../api/tls';
import type { LabelMode } from '../graph/draw';
import { assetLabel, type GraphFilters, type GraphModel } from '../graph/model';
import {
  formatCompact,
  formatCount,
  formatEth,
  formatTimestamp,
  formatUnits,
} from '../lib/format';
import {
  IconClose,
  IconSearch,
} from './Icons';
import {
  Badge,
  Button,
  Checkbox,
  Dot,
  Input,
  MetaList,
  PanelSection,
  PanelTitle,
  RangeInput,
  Stat,
  StatGrid,
  cx,
} from './ui';
import { displayAddress, nativeSymbol } from '../lib/chain';
import { BlockSpanText } from './BlockSpanText';
import { CopyAddress } from './CopyAddress';
import { addressName } from '../lib/labelDisplay';
import { parseFloor, useFiat } from '../lib/fiat';
import { CurrencySelect, Fiat, FiatTotal } from './Fiat';

export interface LabelFetchAction {
  selected: number;
  count: number;
  busy: boolean;
  onFetch: () => void;
}

export type WorkspacePanel = 'case' | 'advanced' | 'addresses' | 'filters' | 'legend' | 'stats' | 'groups' | 'tls' | 'focus' | 'draw' | 'timeline' | 'entities' | 'interplay' | 'risk' | 'registry' | 'claims' | 'rpc' | 'labelsrc' | 'smartimport';

export const WORKSPACE_PANELS: WorkspacePanel[] = ['case', 'addresses', 'smartimport', 'advanced', 'timeline', 'filters', 'groups', 'entities', 'interplay', 'risk', 'registry', 'claims', 'labelsrc', 'rpc', 'focus', 'legend', 'stats', 'tls', 'draw'];

export const WORKSPACE_TITLES: Record<WorkspacePanel, string> = {
  case: 'Case',
  advanced: 'Block range',
  addresses: 'Addresses',
  filters: 'Filters',
  legend: 'Legend',
  stats: 'Graph stats',
  groups: 'Groups & hidden',
  tls: 'IP links',
  focus: 'Focus',
  draw: 'Drawing style',
  timeline: 'Show blocks',
  entities: 'Entities',
  interplay: 'Interplay',
  risk: 'Risk and exposure',
  registry: 'Entity registry',
  claims: 'Review queue',
  rpc: 'RPC nodes',
  labelsrc: 'Label sources',
  smartimport: 'Smart import',
};

interface Props {
  panel: WorkspacePanel;
  model: GraphModel;
  innerUnknown?: number;
  roots: GraphRoot[];
  maxDepth: number;
  filters: GraphFilters;
  onFiltersChange: (next: GraphFilters) => void;
  search: string;
  onSearchChange: (next: string) => void;
  matchCount: number;
  onResetFilters: () => void;
  onRootRemove: (address: string) => void;
  onRootDepthChange: (address: string, depth: number) => void;
  onSelect: (id: string) => void;
  onCenter: (id: string) => void;
  onDone: () => void;
  labelMode: LabelMode;
  onLabelModeChange: (next: LabelMode) => void;
  casePanel?: ReactNode;
  groupsPanel?: ReactNode;
  advancedPanel?: ReactNode;
  addressesForm?: ReactNode;
  labelFetch?: LabelFetchAction;
  focusPanel?: ReactNode;
  timelinePanel?: ReactNode;
  drawPanel?: ReactNode;
  entitiesPanel?: ReactNode;
  interplayPanel?: ReactNode;
  riskPanel?: ReactNode;
  registryPanel?: ReactNode;
  claimsPanel?: ReactNode;
  rpcPanel?: ReactNode;
  labelSourcesPanel?: ReactNode;
  smartImportPanel?: ReactNode;
  ipLinks?: Map<string, IpWalletLink[]>;
}

export function sliderToEth(position: number): number {
  if (position <= 0) return 0;
  return 10 ** ((position / 100) * 6 - 4);
}

function ethToSlider(eth: number): number {
  if (eth <= 0) return 0;
  return Math.round(((Math.log10(eth) + 4) / 6) * 100);
}

export function WorkspacePanelBody({
  panel,
  model,
  innerUnknown = 0,
  roots,
  maxDepth,
  filters,
  onFiltersChange,
  search,
  onSearchChange,
  matchCount,
  onResetFilters,
  onRootRemove,
  onRootDepthChange,
  onSelect,
  onCenter,
  onDone,
  labelMode,
  onLabelModeChange,
  casePanel,
  groupsPanel,
  advancedPanel,
  addressesForm,
  labelFetch,
  focusPanel,
  timelinePanel,
  drawPanel,
  entitiesPanel,
  interplayPanel,
  riskPanel,
  registryPanel,
  claimsPanel,
  rpcPanel,
  labelSourcesPanel,
  smartImportPanel,
  ipLinks,
}: Props) {
  switch (panel) {
    case 'case':
      return <>{casePanel}</>;
    case 'advanced':
      return <>{advancedPanel}</>;
    case 'addresses':
      return (
        <>
          {addressesForm}
          <AddressesPanel
            model={model}
            roots={roots}
            maxDepth={maxDepth}
            onRemove={onRootRemove}
            onDepthChange={onRootDepthChange}
            onSelect={(id) => {
              onSelect(id);
              onDone();
            }}
            onCenter={onCenter}
            labelFetch={labelFetch}
          />
        </>
      );
    case 'filters':
      return (
        <FiltersPanel
          filters={filters}
          onFiltersChange={onFiltersChange}
          model={model}
          search={search}
          onSearchChange={onSearchChange}
          matchCount={matchCount}
          onResetFilters={onResetFilters}
        />
      );
    case 'legend': {
      const counts = { eoa: 0, contract: 0, swap: 0, root: 0 };
      for (const node of model.nodes) {
        counts[node.kind] += 1;
        if (node.root) counts.root += 1;
      }
      return (
        <LegendPanel
          counts={counts}
          showLabels={labelMode !== 'none'}
          onShowLabelsChange={(show) => onLabelModeChange(show ? 'auto' : 'none')}
        />
      );
    }
    case 'stats':
      return <StatsPanel model={model} innerUnknown={innerUnknown} />;
    case 'tls':
      return (
        <TlsPanel
          model={model}
          ipLinks={ipLinks}
          onSelect={(id) => {
            onSelect(id);
            onDone();
          }}
          onCenter={onCenter}
        />
      );
    case 'groups':
      return <>{groupsPanel}</>;
    case 'focus':
      return <>{focusPanel}</>;
    case 'timeline':
      return <>{timelinePanel}</>;
    case 'draw':
      return <>{drawPanel}</>;
    case 'entities':
      return <>{entitiesPanel}</>;
    case 'interplay':
      return <>{interplayPanel}</>;
    case 'risk':
      return <>{riskPanel}</>;
    case 'registry':
      return <>{registryPanel}</>;
    case 'claims':
      return <>{claimsPanel}</>;
    case 'rpc':
      return <>{rpcPanel}</>;
    case 'labelsrc':
      return <>{labelSourcesPanel}</>;
    case 'smartimport':
      return <>{smartImportPanel}</>;
  }
}

function AddressesPanel({ model, roots, maxDepth, onSelect, onCenter, onRemove, onDepthChange, labelFetch }: {
  model: GraphModel;
  roots: GraphRoot[];
  maxDepth: number;
  onSelect: (id: string) => void;
  onCenter: (id: string) => void;
  onRemove: (address: string) => void;
  onDepthChange: (address: string, depth: number) => void;
  labelFetch?: LabelFetchAction;
}) {
  return (
    <PanelSection className="border-b-0 px-3 py-4">
      <div className="mb-3 flex items-center justify-between">
        <PanelTitle className="mb-0">Addresses</PanelTitle>
        <Badge>{formatCount(roots.length)}</Badge>
      </div>
      {labelFetch && (
        <Button
          className="mb-3 h-7 w-full px-2 text-xs"
          disabled={labelFetch.busy || labelFetch.count === 0}
          title="Ask the label providers again for these addresses, even when they were asked before"
          onClick={labelFetch.onFetch}
        >
          {labelFetch.selected > 0 ? `Fetch labels (${labelFetch.selected} selected)` : `Fetch labels (all ${labelFetch.count} on canvas)`}
        </Button>
      )}
      {roots.length === 0 ? (
        <p className="m-0 text-xs leading-relaxed text-text-muted">Add an address above to start an investigation.</p>
      ) : (
        <div className="grid gap-1">
          {roots.map((root) => {
            const node = model.byId.get(root.address);
            return (
              <div key={root.address} className="flex items-center gap-1 rounded-ui-sm px-1 py-1 hover:bg-[color-mix(in_srgb,var(--text-primary)_5%,transparent)]">
                <button
                  type="button"
                  className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-ui-sm border-0 bg-transparent px-1 py-1.5 text-left focus-visible:outline-2 focus-visible:outline-accent disabled:cursor-default disabled:opacity-55"
                  title={node ? displayAddress(root.address) : `${displayAddress(root.address)} — no activity in the current graph`}
                  disabled={!node}
                  onClick={() => { onSelect(root.address); onCenter(root.address); }}
                >
                  <Dot tone={node?.kind ?? 'eoa'} />
                  <span className="min-w-0 flex-1 overflow-hidden text-ellipsis whitespace-nowrap font-mono-ui text-[11px]">
                    {addressName(root.address, 7, 4)}
                  </span>
                </button>
                <CopyAddress address={root.address} />
                <div className="flex items-center text-[10px] text-text-muted" title="Investigation depth">
                  <Button variant="ghost" icon className="size-6" disabled={root.depth <= 0} aria-label={`Less depth for ${root.address}`} onClick={() => onDepthChange(root.address, root.depth - 1)}>−</Button>
                  <span className="w-4 text-center tabular-nums">{root.depth}</span>
                  <Button variant="ghost" icon className="size-6" disabled={root.depth >= maxDepth} aria-label={`More depth for ${root.address}`} onClick={() => onDepthChange(root.address, root.depth + 1)}>+</Button>
                </div>
                <Button variant="ghost" icon className="size-6" aria-label={`Remove ${root.address}`} onClick={() => onRemove(root.address)}>
                  <IconClose size={12} />
                </Button>
              </div>
            );
          })}
        </div>
      )}
    </PanelSection>
  );
}

function TlsPanel({ model, ipLinks, onSelect, onCenter }: {
  model: GraphModel;
  ipLinks?: Map<string, IpWalletLink[]>;
  onSelect: (id: string) => void;
  onCenter: (id: string) => void;
}) {
  const [query, setQuery] = useState('');
  const needle = query.trim().toLowerCase();
  const rows = [...(ipLinks?.entries() ?? [])]
    .filter(([address]) => model.byId.has(address))
    .filter(
      ([address, links]) =>
        !needle || address.includes(needle) || links.some((link) => link.src_ip.toLowerCase().includes(needle)),
    )
    .map(([address, links]) => ({ address, links, top: Math.max(...links.map((link) => link.score)) }))
    .sort((a, b) => b.top - a.top);

  return (
    <PanelSection className="border-b-0 px-3 py-4">
      <div className="mb-3 flex items-center justify-between">
        <PanelTitle className="mb-0">IP ↔ wallet</PanelTitle>
        <Badge>{formatCount(rows.length)}</Badge>
      </div>
      <Input
        className="mb-3 w-full font-mono-ui text-xs"
        placeholder="filter ip or address"
        value={query}
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => setQuery(event.target.value)}
      />
      {rows.length === 0 ? (
        <p className="m-0 text-xs leading-relaxed text-text-muted">
          No ip links among the nodes on this canvas yet. Run correlation from the account menu → TLS deanon.
        </p>
      ) : (
        <div className="grid gap-1.5">
          {rows.map(({ address, links }) => (
            <div key={address} className="relative">
            <CopyAddress address={address} className="absolute right-1.5 top-1.5" />
            <button
              type="button"
              className="grid w-full gap-1 rounded-ui-sm px-2 py-2 pr-8 text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_5%,transparent)] focus-visible:outline-2 focus-visible:outline-accent"
              onClick={() => { onSelect(address); onCenter(address); }}
            >
              <span className="overflow-hidden text-ellipsis whitespace-nowrap font-mono-ui text-[11px] font-medium">
                {addressName(address, 8, 6)}
              </span>
              {links.slice(0, 4).map((link) => (
                <span key={link.src_ip} className="flex items-center justify-between gap-2 pl-2 font-mono-ui text-[11px] text-text-secondary">
                  <span className="truncate">{link.src_ip}</span>
                  <span className="tabular-nums text-text-muted" title={`${link.hits}/${link.address_txs} tx in window`}>{Math.round(link.score * 100)}%</span>
                </span>
              ))}
            </button>
            </div>
          ))}
        </div>
      )}
    </PanelSection>
  );
}

function FiltersPanel({ filters, onFiltersChange, model, search, onSearchChange, matchCount, onResetFilters }: Pick<Props, 'filters' | 'onFiltersChange' | 'model' | 'search' | 'onSearchChange' | 'matchCount' | 'onResetFilters'>) {
  const patch = (next: Partial<GraphFilters>) => onFiltersChange({ ...filters, ...next });
  const symbols = [...new Set(model.stats.assets.filter((flow) => !flow.native).map((flow) => flow.symbol))].slice(0, 40);
  return (
    <PanelSection className="border-b-0 px-3 py-4">
      <PanelTitle>Graph filters</PanelTitle>
      <div className="mb-5 grid gap-[6px]">
        <label className="text-[10px] uppercase tracking-[0.07em] text-text-muted" htmlFor="f-search">Highlight address or label</label>
        <div className="relative">
          <IconSearch className="pointer-events-none absolute left-[9px] top-1/2 -translate-y-1/2 text-text-muted" size={14} />
          <Input id="f-search" className="w-full pl-[30px] font-mono-ui text-xs" value={search} spellCheck={false} autoComplete="off" placeholder="0x…" onChange={(event) => onSearchChange(event.target.value)} />
        </div>
        {search.trim().length > 0 && (
          <p className="m-0 text-[11px] text-text-muted">
            {matchCount > 0 ? `${formatCount(matchCount)} node${matchCount === 1 ? '' : 's'} highlighted` : 'No match in the current graph'}
          </p>
        )}
      </div>

      <FilterGroup title="Transactions">
        <Checkbox checked={filters.showNative} onChange={(event) => patch({ showNative: event.target.checked })}>{nativeSymbol()} transfers</Checkbox>
        <Checkbox checked={filters.showTokens} onChange={(event) => patch({ showTokens: event.target.checked })}>Token transfers</Checkbox>
        <Checkbox checked={filters.showSwaps} onChange={(event) => patch({ showSwaps: event.target.checked })}>Swaps</Checkbox>
        <Checkbox checked={filters.showCalls} onChange={(event) => patch({ showCalls: event.target.checked })}>Contract calls</Checkbox>
        <Checkbox checked={filters.showApprovals} onChange={(event) => patch({ showApprovals: event.target.checked })}>Approvals to spend tokens</Checkbox>
        <Checkbox checked={filters.showDeployments} onChange={(event) => patch({ showDeployments: event.target.checked })}>Contract creation</Checkbox>
        <Checkbox checked={filters.showSystem} onChange={(event) => patch({ showSystem: event.target.checked })}>Network operations: energy, staking</Checkbox>
        <Checkbox checked={filters.showFailed} onChange={(event) => patch({ showFailed: event.target.checked })}>Reverted transactions</Checkbox>
        <Checkbox checked={!filters.hideSelfLoops} onChange={(event) => patch({ hideSelfLoops: !event.target.checked })}>Self transfers</Checkbox>
      </FilterGroup>

      <FilterGroup title="Value">
        <div className="grid gap-2">
          <div className="flex items-baseline justify-between text-xs text-text-secondary">
            <label htmlFor="f-min">Minimum {nativeSymbol()} flow</label>
            <span className="tabular-nums text-text-primary">{filters.minEth <= 0 ? 'Any' : `${formatCompact(filters.minEth)} ${nativeSymbol()}`}</span>
          </div>
          <RangeInput id="f-min" min={0} max={100} step={1} value={ethToSlider(filters.minEth)} onChange={(event) => patch({ minEth: sliderToEth(Number(event.target.value)) })} />
        </div>
        <FiatFloorFilter filters={filters} model={model} onChange={(minFiat) => patch({ minFiat })} />
        <div className="mt-2 grid gap-[6px]">
          <label className="text-xs text-text-secondary" htmlFor="f-asset">Only this asset</label>
          <Input id="f-asset" list="f-asset-list" className="w-full font-mono-ui text-xs" value={filters.asset} spellCheck={false} autoComplete="off" placeholder="USDT, 0x… or empty for all" onChange={(event) => patch({ asset: event.target.value })} />
          <datalist id="f-asset-list">
            <option value={nativeSymbol()} />
            {symbols.map((symbol) => <option key={symbol} value={symbol} />)}
          </datalist>
        </div>
      </FilterGroup>

      <FilterGroup title="Addresses">
        <Checkbox checked={filters.showEoas} onChange={(event) => patch({ showEoas: event.target.checked })}>Wallets (EOA)</Checkbox>
        <Checkbox checked={filters.showContracts} onChange={(event) => patch({ showContracts: event.target.checked })}>Contracts</Checkbox>
        <Checkbox checked={filters.hideIsolated} onChange={(event) => patch({ hideIsolated: event.target.checked })}>Hide unconnected addresses</Checkbox>
        <div className="mt-2 grid grid-cols-3 gap-1" role="radiogroup" aria-label="Labels">
          {(['any', 'labeled', 'unlabeled'] as const).map((value) => (
            <Button key={value} variant="ghost" className={cx('h-7 px-1 text-[11px]', filters.labels === value && 'bg-[color-mix(in_srgb,var(--accent)_12%,transparent)] text-accent')} role="radio" aria-checked={filters.labels === value} onClick={() => patch({ labels: value })}>
              {value === 'any' ? 'Any label' : value === 'labeled' ? 'Labeled' : 'Unlabeled'}
            </Button>
          ))}
        </div>
      </FilterGroup>

      {model.stats.tagKeys.length > 0 || filters.tag !== '' ? (
        <FilterGroup title="Tags">
          <label className="text-xs text-text-secondary" htmlFor="f-tag">Only flows tagged</label>
          <select
            id="f-tag"
            className="h-8 w-full rounded-ui-sm border border-hairline bg-surface-2 px-2 text-xs text-text-primary"
            value={filters.tag}
            onChange={(event) => patch({ tag: event.target.value })}
          >
            <option value="">Any tag or none</option>
            {[...new Set(model.stats.tagKeys.map((key) => key.split('.')[0]))].map((category) => (
              <optgroup key={category} label={category}>
                <option value={category}>All {category}</option>
                {model.stats.tagKeys.filter((key) => key.startsWith(`${category}.`)).map((key) => (
                  <option key={key} value={key}>{key}</option>
                ))}
              </optgroup>
            ))}
          </select>
        </FilterGroup>
      ) : null}

      <FilterGroup title="Structure">
        <Stepper id="f-degree" label="Min counterparties" value={filters.minDegree} min={0} max={50} format={(value) => (value <= 1 ? 'Any' : String(value))} onChange={(minDegree) => patch({ minDegree })} />
        <Stepper id="f-link" label="Min txs per flow" value={filters.minLinkTxs} min={0} max={100} format={(value) => (value <= 1 ? 'Any' : String(value))} onChange={(minLinkTxs) => patch({ minLinkTxs })} />
        <Stepper id="f-hops" label="Max hops from roots" value={filters.maxHops ?? -1} min={-1} max={10} format={(value) => (value < 0 ? 'Any' : String(value))} onChange={(value) => patch({ maxHops: value < 0 ? null : value })} />
      </FilterGroup>

      <div className="mt-4 flex flex-wrap items-center gap-1">
        <Button variant="ghost" onClick={() => patch({ showNative: true, showTokens: true, showSwaps: false, showCalls: false, showApprovals: false, showSystem: false, showDeployments: false, minEth: 0, minFiat: null })}>Transfers only</Button>
        <Button variant="ghost" onClick={onResetFilters}>Reset filters</Button>
      </div>
    </PanelSection>
  );
}

function FiatFloorFilter({ filters, model, onChange }: { filters: GraphFilters; model: GraphModel; onChange: (next: GraphFilters['minFiat']) => void }) {
  const { offered, settings } = useFiat();
  const [draft, setDraft] = useState(filters.minFiat?.value ?? '');
  const [currency, setCurrency] = useState(filters.minFiat?.currency ?? (settings.currency || 'USD'));
  const [applied, setApplied] = useState(filters.minFiat);
  if (applied !== filters.minFiat) {
    setApplied(filters.minFiat);
    if (filters.minFiat?.value !== parseFloor({ value: draft, currency })?.value) setDraft(filters.minFiat?.value ?? '');
    if (filters.minFiat) setCurrency(filters.minFiat.currency);
  }
  if (!offered?.enabled && !filters.minFiat) return null;
  const change = (value: string, code: string) => {
    setDraft(value);
    setCurrency(code);
    onChange(parseFloor({ value, currency: code }));
  };
  return (
    <div className="mt-2 grid gap-[6px]">
      <label className="text-xs text-text-secondary" htmlFor="f-fiat">Transfers worth at least</label>
      <div className="grid grid-cols-[minmax(0,1fr)_84px] gap-1.5">
        <Input id="f-fiat" className="h-8 text-xs" inputMode="decimal" autoComplete="off" placeholder="Any" value={draft} onChange={(event) => change(event.target.value.trim().replace(',', '.'), currency)} />
        <CurrencySelect off={false} value={currency} onChange={(code) => change(draft, code)} />
      </div>
      {filters.minFiat && (
        <p className="m-0 text-[11px] leading-snug text-text-muted">
          {model.stats.unpricedTxs > 0
            ? `${formatCount(model.stats.unpricedTxs)} transfers without a reliable price are kept on the graph`
            : 'Valued at the time of the transaction. Swaps and contract calls are not affected.'}
        </p>
      )}
    </div>
  );
}

function FilterGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="mb-4 grid gap-1 border-t border-hairline pt-3">
      <h3 className="m-0 mb-1 text-[10px] font-semibold uppercase tracking-[0.07em] text-text-muted">{title}</h3>
      {children}
    </div>
  );
}

function Stepper({ id, label, value, min, max, format, onChange }: {
  id: string;
  label: string;
  value: number;
  min: number;
  max: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-2 py-[2px] text-xs text-text-secondary">
      <label htmlFor={id}>{label}</label>
      <div className="flex items-center">
        <Button variant="ghost" icon className="size-6" disabled={value <= min} aria-label={`Less ${label}`} onClick={() => onChange(value - 1)}>−</Button>
        <output id={id} className="w-9 text-center tabular-nums text-text-primary">{format(value)}</output>
        <Button variant="ghost" icon className="size-6" disabled={value >= max} aria-label={`More ${label}`} onClick={() => onChange(value + 1)}>+</Button>
      </div>
    </div>
  );
}

function StatsPanel({ model, innerUnknown }: { model: GraphModel; innerUnknown: number }) {
  const { stats } = model;
  const edges = useMemo(() => model.links.flatMap((link) => link.txs), [model]);
  return (
    <PanelSection className="border-b-0 p-4">
      <StatGrid>
        <Stat label="Addresses" value={formatCount(stats.nodes)} />
        <Stat label="Flows" value={formatCount(stats.links)} />
        <Stat label="Transfers" value={formatCount(stats.transfers)} />
        <Stat label={`${nativeSymbol()} moved`} value={formatEth(stats.volume)} unit={nativeSymbol()} />
      </StatGrid>
      <MetaList className="mt-4">
        <div><dt>Token transfers</dt><dd>{formatCount(stats.tokenTransfers)}</dd></div>
        <div><dt>Swaps</dt><dd>{formatCount(stats.swaps)}</dd></div>
        <div><dt>Contract calls</dt><dd>{formatCount(stats.calls)}</dd></div>
        {stats.approvals > 0 && <div><dt>Approvals to spend tokens</dt><dd>{formatCount(stats.approvals)}</dd></div>}
        {stats.deployments > 0 && <div><dt>Contract creation</dt><dd>{formatCount(stats.deployments)}</dd></div>}
        {stats.systemActions > 0 && <div><dt>Network operations</dt><dd>{formatCount(stats.systemActions)}</dd></div>}
        <div><dt>Blocks</dt><dd>{stats.minBlock ? <BlockSpanText from={stats.minBlock} to={stats.maxBlock} /> : '—'}</dd></div>
        <div><dt>First tx</dt><dd>{formatTimestamp(stats.firstSeen)}</dd></div>
        <div><dt>Last tx</dt><dd>{formatTimestamp(stats.lastSeen)}</dd></div>
        {stats.failedTxs > 0 && <div><dt>Reverted</dt><dd>{formatCount(stats.failedTxs)} tx</dd></div>}
        {innerUnknown > 0 && <div title="No source gave the exact inner transfers of these transactions, so the graph may miss money contracts sent on. On Ethereum an Etherscan key or stored AWS traces help"><dt>Inner transfers unknown</dt><dd className="text-critical">{formatCount(innerUnknown)} tx</dd></div>}
        {stats.unpricedTxs > 0 && <div><dt>Kept without a price</dt><dd>{formatCount(stats.unpricedTxs)} tx</dd></div>}
        {stats.hiddenTxs > 0 && <div><dt>Filtered out</dt><dd>{formatCount(stats.hiddenTxs)} tx</dd></div>}
      </MetaList>
      <div className="mt-4 border-t border-hairline pt-4">
        <PanelTitle>Assets moved · {formatCount(stats.assets.length)}</PanelTitle>
        <div className="mb-3"><FiatTotal label="Estimated value moved" edges={edges} /></div>
        {stats.assets.length === 0 ? (
          <p className="m-0 text-xs text-text-muted">No assets match the current filters.</p>
        ) : (
          <div className="grid gap-1.5">
            {stats.assets.map((flow) => (
              <div className="flex items-center gap-2 text-xs" key={flow.key} title={flow.native ? nativeSymbol() : flow.key}>
                <Dot tone={flow.native ? 'focus' : 'token'} />
                <span className="max-w-[92px] overflow-hidden text-ellipsis whitespace-nowrap font-mono-ui">{assetLabel(flow)}</span>
                <span className="ml-auto grid text-right tabular-nums">
                  {formatUnits(flow.amount, flow.decimals)}
                  <Fiat edges={edges} asset={flow.key} />
                </span>
                <span className="min-w-14 text-right tabular-nums text-text-muted">{formatCount(flow.count)} tx</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </PanelSection>
  );
}

function LegendPanel({ counts, showLabels, onShowLabelsChange }: {
  counts: Record<'eoa' | 'contract' | 'swap' | 'root', number>;
  showLabels: boolean;
  onShowLabelsChange: (show: boolean) => void;
}) {
  return (
    <PanelSection className="border-b-0 px-3 py-4">
      <PanelTitle>Graph legend</PanelTitle>
      <div className="grid gap-2.5">
        <LegendRow kind="eoa" label="Wallet (EOA)" count={counts.eoa} />
        <LegendRow kind="contract" label="Contract" count={counts.contract} square />
        <div className="flex items-center gap-[9px] text-xs text-text-secondary">
          <span className="mx-[2px] size-2 flex-none rotate-45 bg-series-swap" aria-hidden="true" />
          <span>Swap, one transaction</span><span className="ml-auto tabular-nums text-text-muted">{formatCount(counts.swap)}</span>
        </div>
        <div className="flex items-center gap-[9px] text-xs text-text-secondary">
          <span className="size-3 flex-none bg-series-bridge [clip-path:polygon(25%_5%,75%_5%,100%_50%,75%_95%,25%_95%,0_50%)]" aria-hidden="true" />
          <span>Bridge to other chains</span>
        </div>
        <div className="flex items-center gap-[9px] text-xs text-text-secondary">
          <span className="size-3 flex-none rounded-full border-[1.5px] border-text-muted" aria-hidden="true" />
          Investigation root<span className="ml-auto tabular-nums text-text-muted">{formatCount(counts.root)}</span>
        </div>
      </div>
      <div className="mt-4 grid gap-2.5 border-t border-hairline pt-4">
        <div className="flex items-center gap-[9px] text-xs text-text-secondary"><span className="h-[3px] w-[14px] flex-none rounded-[2px] bg-series-token" aria-hidden="true" />Token transfer edge</div>
        <div className="flex items-center gap-[9px] text-xs text-text-secondary"><span className="h-[3px] w-[14px] flex-none rounded-[2px] bg-series-bridge" aria-hidden="true" />Transfer through a bridge</div>
        <div className="flex items-center gap-[9px] text-xs text-text-secondary"><span className="h-[3px] w-[14px] flex-none rounded-[2px] bg-[repeating-linear-gradient(90deg,var(--edge)_0_4px,transparent_4px_7px)]" aria-hidden="true" />Contract call edge</div>
        <LegendLine tone="bg-series-contract" line={4} step={7}>Contract creation</LegendLine>
        <LegendLine tone="bg-series-approval" line={4} step={7}>Approval to spend tokens</LegendLine>
        <LegendLine tone="bg-edge" line={2} step={5}>Network operation: energy, staking</LegendLine>
        <LegendLine tone="bg-edge" line={3} step={10}>Failed, no money moved</LegendLine>
      </div>
      <div className="mt-4 border-t border-hairline pt-3">
        <Checkbox checked={showLabels} onChange={(event) => onShowLabelsChange(event.target.checked)}>
          Show labels
        </Checkbox>
      </div>
      <p className="mb-0 mt-4 text-[11px] leading-relaxed text-text-muted">Arrows point from sender to receiver. Node size represents turnover, counterparties and transaction count. Edge width represents flow and transaction count.</p>
    </PanelSection>
  );
}

function LegendLine({ tone, line, step, children }: { tone: string; line: number; step: number; children: string }) {
  return (
    <div className="flex items-center gap-[9px] text-xs text-text-secondary">
      <span className={cx('h-[3px] w-[14px] flex-none', tone)} style={{ maskImage: `repeating-linear-gradient(90deg, #000 0 ${line}px, transparent ${line}px ${step}px)` }} aria-hidden="true" />{children}
    </div>
  );
}

function LegendRow({ kind, label, count, square }: { kind: 'eoa' | 'contract'; label: string; count: number; square?: boolean }) {
  return (
    <div className="flex items-center gap-[9px] text-xs text-text-secondary">
      <span className={cx('size-3 flex-none rounded-full border-[1.5px] border-plane shadow-[0_0_0_1px_var(--hairline)]', kind === 'eoa' && 'bg-series-eoa text-series-eoa', kind === 'contract' && 'bg-series-contract text-series-contract', square && 'rounded-[3px]')} aria-hidden="true" />
      {label}<span className="ml-auto tabular-nums text-text-muted">{formatCount(count)}</span>
    </div>
  );
}
