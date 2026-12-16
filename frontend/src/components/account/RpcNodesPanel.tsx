import { useCallback, useEffect, useRef, useState } from 'react';

import type { ChainInfo } from '../../api/types';
import {
  rpcNodeApi,
  rpcPoolApi,
  type PersonalRpcNode,
  type RpcHeaderInput,
  type SharedRpcNode,
} from '../../api/account';
import { formatRelative } from '../../lib/format';
import { addPickedNodes, isBusy, setPickedNodes, startDiscovery, useDiscoveryJob, useDiscoveryJobs, watchDiscovery } from '../../lib/rpcDiscovery';
import { FormError, errorText } from '../Modal';
import { Button, Checkbox, Input, PanelSection, PanelTitle, cx, focusRing } from '../ui';
import { RpcHeadersEditor, inputsOf, rowsOf, type HeaderRow } from './RpcHeadersEditor';

interface Props {
  chains: ChainInfo[];
  chainId: number | null;
  curator: boolean;
  sealed: boolean;
}

type Tab = 'mine' | 'pool';
type AnyNode = PersonalRpcNode | SharedRpcNode;

const selectClass = cx(
  'h-[30px] w-full cursor-pointer rounded-ui-sm border border-hairline bg-plane px-2 text-xs text-inherit hover:border-hairline-strong',
  focusRing,
);

interface Api<T extends AnyNode> {
  list: (chain: number) => Promise<T[]>;
  add: (chain: number, url: string, headers: RpcHeaderInput[]) => Promise<unknown>;
  update: (id: string, change: { url?: string; headers?: RpcHeaderInput[]; enabled?: boolean }) => Promise<unknown>;
  delete: (id: string) => Promise<unknown>;
}

const mineApi: Api<PersonalRpcNode> = {
  list: (chain) => rpcNodeApi.list(chain),
  add: rpcNodeApi.add,
  update: rpcNodeApi.update,
  delete: rpcNodeApi.delete,
};

const poolApi: Api<SharedRpcNode> = {
  list: (chain) => rpcPoolApi.list(chain),
  add: rpcPoolApi.add,
  update: rpcPoolApi.update,
  delete: rpcPoolApi.delete,
};

export function RpcNodesPanel({ chains, chainId, curator, sealed }: Props) {
  const jobs = useDiscoveryJobs();
  const [tab, setTab] = useState<Tab>(() => (curator && [...jobs.values()].some((job) => isBusy(job) || !job.seen) ? 'pool' : 'mine'));
  const [override, setOverride] = useState<number | null>(() => {
    const pending = [...jobs.values()].find((job) => isBusy(job) || !job.seen);
    return curator && pending && pending.chainId !== chainId ? pending.chainId : null;
  });

  const firstChain = useRef(chainId);
  useEffect(() => {
    if (firstChain.current === chainId) return;
    firstChain.current = chainId;
    setOverride(null);
  }, [chainId]);

  const chain = override ?? chainId ?? chains[0]?.chain_id ?? 1;
  const version = jobs.get(chain)?.added ?? 0;
  const name = chains.find((candidate) => candidate.chain_id === chain)?.name ?? `Chain ${chain}`;

  return (
    <>
      <PanelSection>
        <PanelTitle>Blockchain</PanelTitle>
        <select
          className={selectClass}
          value={chain}
          aria-label="Blockchain to configure"
          onChange={(event) => {
            const next = Number(event.target.value);
            setOverride(next === chainId ? null : next);
          }}
        >
          {chains.map((candidate) => (
            <option key={candidate.chain_id} value={candidate.chain_id}>{candidate.name}</option>
          ))}
        </select>
        <p className="mb-0 mt-2 text-[11px] leading-relaxed text-text-muted">
          Everything below applies to {name}.{override !== null ? ' Follows the header again when you change the chain there.' : ' Follows the chain picked in the header.'}
        </p>
        {curator && (
          <div className="mt-2.5 flex gap-1.5">
            <Button aria-pressed={tab === 'mine'} onClick={() => setTab('mine')}>My nodes</Button>
            <Button aria-pressed={tab === 'pool'} onClick={() => setTab('pool')}>Server pool</Button>
          </div>
        )}
        <p className="mb-0 mt-2.5 text-[11px] leading-relaxed text-text-muted">
          {tab === 'mine'
            ? 'Your own nodes go first for your requests and fall back to the shared pool. Nobody else uses them.'
            : 'Nodes the whole server uses, kept in the database. Public nodes are fetched from the network only while a chain has none.'}
        </p>
      </PanelSection>
      {tab === 'mine' ? (
        <NodeList key={`mine-${chain}`} api={mineApi} chain={chain} shared={false} sealed={sealed} />
      ) : (
        <>
          <NodeList key={`pool-${chain}-${version}`} api={poolApi} chain={chain} shared sealed={sealed} />
          <Discover key={`discover-${chain}`} chain={chain} />
        </>
      )}
    </>
  );
}

function NodeList<T extends AnyNode>({ api, chain, shared, sealed }: { api: Api<T>; chain: number; shared: boolean; sealed: boolean }) {
  const [nodes, setNodes] = useState<T[] | null>(null);
  const [url, setUrl] = useState('');
  const [headers, setHeaders] = useState<HeaderRow[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      setNodes(await api.list(chain));
    } catch (cause) {
      setError(errorText(cause));
      setNodes([]);
    }
  }, [api, chain]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const add = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.add(chain, url.trim(), inputsOf(headers));
      setUrl('');
      setHeaders([]);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const act = async (work: () => Promise<unknown>) => {
    setError(null);
    try {
      await work();
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <>
      <PanelSection>
        <PanelTitle>Add a node</PanelTitle>
        <form
          className="grid gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void add();
          }}
        >
          <Input
            className="h-[30px] w-full font-mono-ui"
            placeholder="https://mainnet.example.io/v3/your-key"
            value={url}
            spellCheck={false}
            autoComplete="off"
            aria-label="Node URL"
            onChange={(event) => setUrl(event.target.value)}
          />
          <details className="text-xs text-text-secondary">
            <summary className="cursor-pointer select-none">Custom headers{headers.length > 0 ? ` (${headers.length})` : ''}</summary>
            <div className="mt-2">{sealed ? <RpcHeadersEditor rows={headers} onChange={setHeaders} /> : <NoKey />}</div>
          </details>
          <Button type="submit" variant="primary" disabled={busy || !url.trim()}>{busy ? 'Checking…' : 'Check and add'}</Button>
        </form>
        <p className="mb-0 mt-2 text-[11px] leading-relaxed text-text-muted">
          The node must answer as this chain, with its headers, before it is saved.{' '}
          {sealed ? 'URLs and header values are stored encrypted and never shown again.' : 'Keys in the URL stay on the server and are never shown again.'}
        </p>
        <FormError message={error} />
      </PanelSection>
      <PanelSection>
        <PanelTitle>{shared ? 'Server pool' : 'My nodes'}{nodes ? ` · ${nodes.length}` : ''}</PanelTitle>
        {nodes === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
        {nodes !== null && nodes.length === 0 && (
          <p className="m-0 py-3 text-center text-[12px] text-text-muted">
            {shared ? 'No stored nodes on this chain. It uses the public list.' : 'No nodes of your own on this chain.'}
          </p>
        )}
        <div className="grid gap-1.5">
          {nodes?.map((node) => (
            <NodeRow
              key={node.id}
              node={node}
              sealed={sealed}
              open={editing === node.id}
              onToggle={() => setEditing(editing === node.id ? null : node.id)}
              onSave={(change) => act(async () => { await api.update(node.id, change); setEditing(null); })}
              onEnabled={(enabled) => act(() => api.update(node.id, { enabled }))}
              onDelete={() => act(() => api.delete(node.id))}
            />
          ))}
        </div>
      </PanelSection>
    </>
  );
}

function NodeRow({
  node,
  open,
  sealed,
  onToggle,
  onSave,
  onEnabled,
  onDelete,
}: {
  node: AnyNode;
  open: boolean;
  sealed: boolean;
  onToggle: () => void;
  onSave: (change: { url?: string; headers: RpcHeaderInput[] }) => Promise<void>;
  onEnabled?: (enabled: boolean) => void;
  onDelete: () => void;
}) {
  const [url, setUrl] = useState('');
  const [headers, setHeaders] = useState<HeaderRow[]>(() => rowsOf(node.headers));
  const [busy, setBusy] = useState(false);
  const enabled = node.enabled;
  const source = 'source' in node ? node.source : null;

  useEffect(() => {
    if (open) {
      setUrl('');
      setHeaders(rowsOf(node.headers));
    }
  }, [open, node.headers]);

  const save = async () => {
    setBusy(true);
    try {
      await onSave({ url: url.trim() || undefined, headers: inputsOf(headers) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="rounded-ui-sm border border-hairline bg-[color-mix(in_srgb,var(--text-primary)_2%,transparent)]">
      <div className="flex items-start gap-2 px-2 py-1.5">
        <div className={cx('min-w-0 flex-1', !enabled && 'opacity-55')}>
          <div className="break-all font-mono-ui text-xs font-medium leading-snug">{node.label}</div>
          <div className="text-[11px] text-text-muted">
            {enabled ? '' : 'off · '}
            {source ? `${source} · ` : ''}
            {node.headers.length > 0 ? `${node.headers.length} header${node.headers.length === 1 ? '' : 's'} · ` : ''}
            {formatRelative(Date.parse(node.created_at) / 1000)}
          </div>
        </div>
        {onEnabled && (
          <Button
            variant="ghost"
            className="h-6 px-1.5 text-[11px]"
            title={enabled ? 'Stop using this node without deleting it' : 'Use this node again'}
            onClick={() => onEnabled(!enabled)}
          >
            {enabled ? 'Disable' : 'Enable'}
          </Button>
        )}
        <Button variant="ghost" className="h-6 px-1.5 text-[11px]" aria-expanded={open} onClick={onToggle}>{open ? 'Close' : 'Configure'}</Button>
        <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" onClick={onDelete}>Delete</Button>
      </div>
      {open && (
        <div className="grid gap-2 border-t border-hairline p-2">
          <Input
            className="h-[30px] w-full font-mono-ui"
            placeholder="New URL, empty keeps the current one"
            value={url}
            spellCheck={false}
            autoComplete="off"
            aria-label="New URL"
            onChange={(event) => setUrl(event.target.value)}
          />
          {sealed || headers.length > 0 ? <RpcHeadersEditor rows={headers} onChange={setHeaders} /> : <NoKey />}
          <Button variant="primary" disabled={busy} onClick={() => void save()}>{busy ? 'Checking…' : 'Save'}</Button>
        </div>
      )}
    </div>
  );
}

function NoKey() {
  return (
    <p className="m-0 text-[11px] leading-relaxed text-text-muted">
      Custom headers carry secrets, so the server stores them encrypted. Set RPC_SECRETS_KEY on the server to turn them on.
    </p>
  );
}

function Discover({ chain }: { chain: number }) {
  const job = useDiscoveryJob(chain);
  const { found, picked, error, notice, probing, adding, total, probed } = job;
  const percent = total > 0 ? Math.round((probed / total) * 100) : 0;

  useEffect(() => watchDiscovery(chain), [chain]);

  const toggle = (url: string) => {
    const next = new Set(picked);
    if (!next.delete(url)) next.add(url);
    setPickedNodes(chain, next);
  };

  return (
    <PanelSection>
      <PanelTitle>Public nodes</PanelTitle>
      <Button disabled={probing} onClick={() => startDiscovery(chain)}>{probing ? 'Probing in the background…' : found === null ? 'Fetch from network' : 'Fetch again'}</Button>
      <p className="mb-0 mt-2 text-[11px] leading-relaxed text-text-muted">
        Takes the public chainlist, probes every node of this chain and lists what answered as soon as it answers. Pick the ones to keep.
        {probing ? ' It keeps running on the server if you close this panel.' : ''}
      </p>
      {probing && total > 0 && (
        <div className="mt-2 grid gap-1 text-[11px] tabular-nums text-text-muted">
          <div className="flex justify-between"><span>{probed} of {total} probed · {found?.length ?? 0} answered</span><span>{percent}%</span></div>
          <div className="h-1 overflow-hidden rounded-full bg-[color-mix(in_srgb,var(--text-primary)_10%,transparent)]">
            <div className="h-full bg-accent [transition:width_200ms_ease]" style={{ width: `${percent}%` }} />
          </div>
        </div>
      )}
      <FormError message={error} />
      {notice && <p className="mb-0 mt-2 text-[12px] text-text-secondary">{notice}</p>}
      {found !== null && found.length === 0 && !probing && <p className="mb-0 mt-2 text-[12px] text-text-muted">No public node answered.</p>}
      {found !== null && found.length > 0 && (
        <div className="mt-2 grid gap-2">
          <div className="grid max-h-[280px] gap-0.5 overflow-y-auto">
            {found.map((node) => (
              <Checkbox key={node.url} checked={picked.has(node.url)} disabled={node.added || adding} onChange={() => toggle(node.url)}>
                <span className="grid min-w-0 flex-1">
                  <span className="truncate font-mono-ui text-xs">{node.url.replace(/^https?:\/\//, '')}</span>
                  <span className="text-[11px] text-text-muted">
                    {node.latency_ms} ms · #{node.head}
                    {node.lagging ? ' · behind' : ''}
                    {node.added ? ' · in pool' : ''}
                  </span>
                </span>
              </Checkbox>
            ))}
          </div>
          <div className="flex items-center justify-between gap-2">
            <div className="flex gap-1">
              <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={adding} onClick={() => setPickedNodes(chain, new Set(found.filter((node) => !node.added && !node.lagging).map((node) => node.url)))}>Fit</Button>
              <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={adding} onClick={() => setPickedNodes(chain, new Set())}>None</Button>
            </div>
            <Button variant="primary" disabled={adding || picked.size === 0} onClick={() => addPickedNodes(chain)}>
              {adding ? 'Checking in the background…' : `Add selected (${picked.size})`}
            </Button>
          </div>
          {probing && <p className="m-0 text-[11px] text-text-muted">Nodes that fall behind the others are marked once the probe ends.</p>}
        </div>
      )}
    </PanelSection>
  );
}
