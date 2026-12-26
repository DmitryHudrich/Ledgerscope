import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { CopyAddress } from '../CopyAddress';

import type { ChainInfo } from '../../api/types';
import {
  LABEL_SOURCE_KINDS,
  labelApi,
  labelOwnerName,
  type LabelSourceKind,
  type Me,
  type UserLabel,
} from '../../api/account';
import { scopeRequest } from '../../api/registry';
import { displayAddress, parseAddressInput } from '../../lib/chain';
import { formatRelative, shortAddress } from '../../lib/format';
import { FormError, Modal, errorText } from '../Modal';
import { IconSearch } from '../Icons';
import { ScopePicker, Select, ShareTeams } from '../registry/common';
import { Button, Input, cx, focusRing } from '../ui';
import {
  LabelVersions,
  SourceFields,
  SourceLine,
  blankSource,
  draftOf,
  sourceInput,
  sourceProblem,
  type SourceDraft,
} from './LabelSource';
import { oneOf, useStored } from '../../lib/stored';

interface Props {
  me: Me;
  chains: ChainInfo[];
  chainId: number | null;
  onFocusAddress: (address: string) => void;
  onChanged: (address: string) => void;
  onClose: () => void;
}

type OwnerFilter = 'all' | 'user' | 'team' | 'global' | 'canvas' | 'case' | 'shared';

const OWNER_FILTERS: Array<{ id: OwnerFilter; label: string }> = [
  { id: 'all', label: 'Every owner' },
  { id: 'user', label: 'Personal' },
  { id: 'team', label: 'Teams' },
  { id: 'global', label: 'Global' },
  { id: 'canvas', label: 'This canvas' },
  { id: 'case', label: 'This case' },
  { id: 'shared', label: 'Shared with me' },
];

function ownedBy(label: UserLabel, filter: OwnerFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'shared') return label.shared_via !== null;
  return label.shared_via === null && label.owner.kind === filter;
}

export function LabelsDialog({ me, chains, chainId, onFocusAddress, onChanged, onClose }: Props) {
  const [labels, setLabels] = useState<UserLabel[] | null>(null);
  const [chainFilter, setChainFilter] = useState<string>(chainId !== null ? String(chainId) : 'all');
  const [ownerFilter, setOwnerFilter] = useStored<OwnerFilter>('labels.owner', 'all', oneOf<OwnerFilter>(['all', 'user', 'team', 'global', 'canvas', 'case', 'shared']));
  const [kindFilter, setKindFilter] = useStored<LabelSourceKind | 'all'>('labels.kind', 'all', oneOf<LabelSourceKind | 'all'>(['all', 'user', 'provider', 'agent', 'heuristic']));
  const [query, setQuery] = useState('');
  const [editing, setEditing] = useState<string | null>(null);
  const [value, setValue] = useState('');
  const [note, setNote] = useState('');
  const [source, setSource] = useState<SourceDraft>(blankSource);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [deleting, setDeleting] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = async () => {
    try {
      setLabels(await labelApi.list(chainFilter === 'all' ? undefined : Number(chainFilter)));
    } catch (cause) {
      setError(errorText(cause));
      setLabels([]);
    }
  };

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chainFilter]);

  const needle = query.trim().toLowerCase();
  const shown = useMemo(
    () => (labels ?? []).filter((label) =>
      ownedBy(label, ownerFilter)
      && (kindFilter === 'all' || label.source.kind === kindFilter)
      && (!needle
        || label.value.toLowerCase().includes(needle)
        || label.note.toLowerCase().includes(needle)
        || label.source.name.toLowerCase().includes(needle)
        || label.source.reference.toLowerCase().includes(needle)
        || label.address.toLowerCase().includes(needle)
        || displayAddress(label.address).toLowerCase().includes(needle))),
    [labels, needle, ownerFilter, kindFilter],
  );

  const chainName = (id: number) => chains.find((chain) => chain.chain_id === id)?.name ?? `Chain ${id}`;

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const startEdit = (label: UserLabel) => {
    setEditing(label.id);
    setValue(label.value);
    setNote(label.note);
    setSource(draftOf(label.source));
    setDeleting(null);
  };

  const save = (label: UserLabel) => attempt(async () => {
    const problem = sourceProblem(source);
    if (problem) throw new Error(problem);
    await labelApi.update(label.id, value, note, undefined, sourceInput(source));
    setEditing(null);
    onChanged(label.address);
    await reload();
  });

  const remove = (label: UserLabel) => attempt(async () => {
    await labelApi.delete(label.id);
    setDeleting(null);
    onChanged(label.address);
    await reload();
  });

  const toggleVersions = (id: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const counts = useMemo(() => {
    const byKind = new Map<LabelSourceKind, number>();
    for (const label of labels ?? []) byKind.set(label.source.kind, (byKind.get(label.source.kind) ?? 0) + 1);
    return byKind;
  }, [labels]);

  return (
    <Modal
      title="Labels"
      subtitle="Every label you can see, with where it came from and every version it went through. They show on the graph before the providers’ ones."
      onClose={onClose}
      width="xl"
    >
      <div className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <label className="flex h-8 min-w-[200px] flex-1 items-center gap-2 rounded-ui-sm border border-hairline bg-plane px-2.5 text-text-muted focus-within:border-accent">
            <IconSearch size={14} />
            <input
              className="h-full min-w-0 flex-1 bg-transparent text-[13px] text-text-primary outline-none placeholder:text-text-muted"
              placeholder="Search label, note, source or address"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          <Select aria-label="Chain" value={chainFilter} onChange={(event) => setChainFilter(event.target.value)}>
            <option value="all">Every chain</option>
            {chains.map((chain) => (
              <option key={chain.chain_id} value={String(chain.chain_id)}>{chain.name}</option>
            ))}
          </Select>
          <Select aria-label="Owner" value={ownerFilter} onChange={(event) => setOwnerFilter(event.target.value as OwnerFilter)}>
            {OWNER_FILTERS.map((filter) => (
              <option key={filter.id} value={filter.id}>{filter.label}</option>
            ))}
          </Select>
          <Select aria-label="Source" value={kindFilter} onChange={(event) => setKindFilter(event.target.value as LabelSourceKind | 'all')}>
            <option value="all">Every source</option>
            {LABEL_SOURCE_KINDS.map((kind) => (
              <option key={kind.id} value={kind.id}>{kind.label} · {counts.get(kind.id) ?? 0}</option>
            ))}
          </Select>
          <Button variant="primary" className="h-8" onClick={() => setCreating((open) => !open)}>
            {creating ? 'Close form' : 'New label'}
          </Button>
        </div>

        {creating && (
          <CreateLabel
            me={me}
            chains={chains}
            chainId={chainFilter === 'all' ? chainId : Number(chainFilter)}
            onCreated={async (label) => {
              onChanged(label.address);
              await reload();
            }}
          />
        )}

        <FormError message={error} />
        {labels === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
        {labels !== null && shown.length === 0 && (
          <p className="m-0 py-6 text-center text-[13px] text-text-muted">
            {needle || ownerFilter !== 'all' || kindFilter !== 'all' ? 'Nothing matches.' : 'No labels yet. Add one here or select an address on the graph.'}
          </p>
        )}
        {labels !== null && shown.length > 0 && (
          <p className="m-0 text-[11px] text-text-muted">{shown.length} of {labels.length}</p>
        )}

        <div className="grid gap-1">
          {shown.map((label) => (
            <div key={label.id} className="grid gap-1.5 rounded-ui-sm border border-transparent px-2.5 py-2 hover:border-hairline">
              {editing === label.id ? (
                <form
                  className="grid gap-1.5"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void save(label);
                  }}
                >
                  <Input className="h-8 text-[13px]" maxLength={64} value={value} autoFocus aria-label="Label" onChange={(event) => setValue(event.target.value)} />
                  <Input className="h-8 text-xs" maxLength={500} placeholder="Note" aria-label="Note" value={note} onChange={(event) => setNote(event.target.value)} />
                  <SourceFields value={source} onChange={setSource} />
                  <div className="flex gap-2">
                    <Button type="submit" variant="primary" className="h-7" disabled={busy || !value.trim()}>Save as new version</Button>
                    <Button className="h-7" onClick={() => setEditing(null)}>Cancel</Button>
                  </div>
                </form>
              ) : (
                <div className="flex items-start gap-3">
                  <div className="grid min-w-0 flex-1 gap-0.5">
                    <div className="truncate text-[13px] font-medium">{label.value}</div>
                    <div className="flex flex-wrap items-center gap-x-1">
                      <button
                        type="button"
                        className={cx('cursor-pointer font-mono-ui text-[11px] text-text-muted hover:text-accent', focusRing)}
                        title={displayAddress(label.address)}
                        onClick={() => onFocusAddress(label.address)}
                      >
                        {shortAddress(displayAddress(label.address), 8, 6)}
                      </button>
                      <CopyAddress address={label.address} className="ml-0.5" />
                    </div>
                    {label.note && <div className="text-[11px] text-text-secondary">{label.note}</div>}
                    <SourceLine source={label.source} />
                  </div>
                  <div className="grid flex-none justify-items-end gap-1 text-[11px] text-text-muted">
                    <span>{labelOwnerName(label)}</span>
                    <span>{chainName(label.chain_id)} · {formatRelative(Date.parse(label.updated_at) / 1000)}</span>
                    <div className="flex gap-0.5">
                      <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => toggleVersions(label.id)}>
                        {expanded.has(label.id) ? 'Hide versions' : 'Versions'}
                      </Button>
                      {label.writable && (
                        <>
                          <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => startEdit(label)}>Edit</Button>
                          <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" onClick={() => setDeleting(label.id)}>Delete</Button>
                        </>
                      )}
                    </div>
                  </div>
                </div>
              )}
              {deleting === label.id && (
                <div className="flex flex-wrap items-center gap-2 rounded-ui-sm border border-[color-mix(in_srgb,var(--critical)_45%,transparent)] px-2 py-1.5 text-[11px]">
                  <span className="min-w-0 flex-1 text-critical">The label and all its versions are removed. This cannot be undone.</span>
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => void remove(label)}>Delete for good</Button>
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setDeleting(null)}>Keep</Button>
                </div>
              )}
              {expanded.has(label.id) && (
                <LabelVersions
                  label={label}
                  onChanged={(next) => {
                    onChanged(label.address);
                    if (!next) {
                      setExpanded((current) => {
                        const rest = new Set(current);
                        rest.delete(label.id);
                        return rest;
                      });
                    }
                    void reload();
                  }}
                />
              )}
            </div>
          ))}
        </div>
      </div>
    </Modal>
  );
}

function CreateLabel({ me, chains, chainId, onCreated }: {
  me: Me;
  chains: ChainInfo[];
  chainId: number | null;
  onCreated: (label: UserLabel) => Promise<void>;
}) {
  const [chain, setChain] = useState<string>(chainId !== null ? String(chainId) : String(chains[0]?.chain_id ?? ''));
  const [address, setAddress] = useState('');
  const [value, setValue] = useState('');
  const [note, setNote] = useState('');
  const [source, setSource] = useState<SourceDraft>(blankSource);
  const [owner, setOwner] = useState('user');
  const [shared, setShared] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    const parsed = parseAddressInput(address);
    if (!parsed) {
      setError('This is not an address.');
      return;
    }
    const problem = sourceProblem(source);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    try {
      const label = await labelApi.create(Number(chain), parsed, value, note, scopeRequest(owner), shared, sourceInput(source));
      setAddress('');
      setValue('');
      setNote('');
      await onCreated(label);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="grid gap-2 rounded-ui-sm border border-hairline p-3" onSubmit={(event) => void submit(event)}>
      <div className="grid grid-cols-[minmax(0,160px)_minmax(0,1fr)] gap-1.5">
        <Select aria-label="Chain" value={chain} onChange={(event) => setChain(event.target.value)}>
          {chains.map((entry) => (
            <option key={entry.chain_id} value={String(entry.chain_id)}>{entry.name}</option>
          ))}
        </Select>
        <Input className="h-8 font-mono-ui text-xs" placeholder="Address" aria-label="Address" value={address} onChange={(event) => setAddress(event.target.value)} />
      </div>
      <Input className="h-8 text-[13px]" placeholder="Label" aria-label="Label" maxLength={64} value={value} onChange={(event) => setValue(event.target.value)} />
      <Input className="h-8 text-xs" placeholder="Note, optional" aria-label="Note" maxLength={500} value={note} onChange={(event) => setNote(event.target.value)} />
      <SourceFields value={source} onChange={setSource} />
      <div className="grid gap-1">
        <span className="text-[11px] text-text-secondary">Who sees this label</span>
        <ScopePicker me={me} value={owner} onChange={setOwner} label="Who sees this label" />
      </div>
      <ShareTeams scope={owner} value={shared} onChange={setShared} />
      <FormError message={error} />
      <div>
        <Button type="submit" variant="primary" className="h-8" disabled={busy || !value.trim() || !address.trim() || !chain}>Add label</Button>
      </div>
    </form>
  );
}
