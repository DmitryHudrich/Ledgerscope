import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';

import { LABEL_SOURCE_KINDS, labelApi, labelOwnerName, type LabelSourceKind, type Me, type UserLabel } from '../../api/account';
import {
  labelTableApi,
  type LabelBulkAction,
  type LabelGroup,
  type LabelOrigin,
  type LabelTablePage,
  type LabelTableQuery,
  type ProviderRow,
  type WritableLabel,
} from '../../api/labelTable';
import { scopeRequest } from '../../api/registry';
import type { ChainInfo } from '../../api/types';
import { displayAddress } from '../../lib/chain';
import { formatCount, formatRelative, shortAddress } from '../../lib/format';
import { CopyAddress } from '../CopyAddress';
import { IconEye, IconEyeOff, IconHistory, IconPencil, IconStar } from '../Icons';
import { ConfidenceEdit, EvidenceEdit, LabelVersions, SourceFields, SourceLine, blankSource, draftOf, sourceInput, sourceProblem, type SourceDraft } from '../account/LabelSource';
import { FormError, errorText } from '../Modal';
import { ScopePicker, ShareTeams } from '../registry/common';
import { Button, Input, cx, focusRing } from '../ui';
import { MarkVersions } from './MarkVersions';
import { ConflictToggle, DateFilter, MultiFilter, SearchBox } from './LabelFilters';
import { labelMark, setLabelMark, useLabelDisplay } from '../../lib/labelDisplay';
import { flag, listOf, oneOf, text as storedText, useStored, type Parse } from '../../lib/stored';

const PAGE = 50;
const TYPING_MS = 300;

const ORIGINS: Array<{ id: LabelOrigin; label: string }> = [
  { id: 'user', label: 'Personal' },
  { id: 'team', label: 'Teams' },
  { id: 'global', label: 'Global' },
  { id: 'canvas', label: 'This canvas' },
  { id: 'case', label: 'This case' },
  { id: 'shared', label: 'Shared with me' },
  { id: 'provider', label: 'Providers' },
];

type Pending = 'delete' | 'share' | 'move' | 'source' | null;

interface Props {
  me: Me;
  chains: ChainInfo[];
  chainId: number | null;
  onFocusAddress: (address: string) => void;
  onChanged: (addresses: string[], chainId: number) => void;
}

function dayStart(value: string, shift = 0): number | undefined {
  if (!value) return undefined;
  const at = new Date(`${value}T00:00:00`);
  if (Number.isNaN(at.getTime())) return undefined;
  at.setDate(at.getDate() + shift);
  return Math.floor(at.getTime() / 1000);
}

export function LabelTable({ me, chains, chainId, onFocusAddress, onChanged }: Props) {
  const [chain, setChain] = useStored<string[]>('label-table.chain', chainId === null ? [] : [String(chainId)], listOf(storedText));
  const [origin, setOrigin] = useStored<LabelOrigin[]>('label-table.origin', [], listOf(storedText as Parse<LabelOrigin>));
  const [kind, setKind] = useStored<LabelSourceKind[]>('label-table.kind', [], listOf(oneOf<LabelSourceKind>(['user', 'provider', 'agent', 'heuristic'])));
  const [source, setSource] = useStored<string[]>('label-table.source', [], listOf(storedText));
  const [author, setAuthor] = useStored<string[]>('label-table.author', [], listOf(storedText));
  const [from, setFrom] = useStored('label-table.from', '', storedText);
  const [to, setTo] = useStored('label-table.to', '', storedText);
  const [text, setText] = useState('');
  const [needle, setNeedle] = useState('');
  const [conflicts, setConflicts] = useStored('label-table.conflicts', false, flag);
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<LabelTablePage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<ReadonlyMap<string, WritableLabel>>(new Map());
  const [revision, setRevision] = useState(0);
  const marksVersion = useLabelDisplay();

  useEffect(() => {
    const timer = window.setTimeout(() => setNeedle(text.trim()), TYPING_MS);
    return () => window.clearTimeout(timer);
  }, [text]);

  const query = useMemo<LabelTableQuery>(() => ({
    chain_id: chain.map(Number),
    origin,
    kind,
    source,
    author,
    from: dayStart(from),
    until: dayStart(to, 1),
    q: needle || undefined,
    conflicts,
  }), [chain, origin, kind, source, author, from, to, needle, conflicts]);

  useEffect(() => {
    setOffset(0);
    setSelected(new Map());
  }, [query]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    labelTableApi.page({ ...query, offset, limit: PAGE }, controller.signal)
      .then((next) => {
        setPage(next);
        setError(null);
        setLoading(false);
      })
      .catch((cause) => {
        if (controller.signal.aborted) return;
        setError(errorText(cause));
        setLoading(false);
      });
    return () => controller.abort();
  }, [query, offset, revision, marksVersion]);

  const reload = useCallback(() => setRevision((value) => value + 1), []);

  const changed = useCallback((items: Array<{ chain_id: number; address: string }>) => {
    const byChain = new Map<number, Set<string>>();
    for (const item of items) byChain.set(item.chain_id, (byChain.get(item.chain_id) ?? new Set()).add(item.address));
    for (const [id, addresses] of byChain) onChanged([...addresses], id);
    reload();
  }, [onChanged, reload]);

  const chainName = (id: number) => chains.find((entry) => entry.chain_id === id)?.name ?? `Chain ${id}`;

  const toggle = (items: WritableLabel[], on: boolean) => {
    setSelected((current) => {
      const next = new Map(current);
      for (const item of items) {
        if (on) next.set(item.id, item);
        else next.delete(item.id);
      }
      return next;
    });
  };

  const total = page?.total_addresses ?? 0;
  const chosen = page?.writable.filter((item) => selected.has(item.id)).length ?? 0;
  const filtered = conflicts || !!(text || from || to) || [chain, origin, kind, source, author].some((list) => list.length > 0);

  const clearFilters = () => {
    setText('');
    setNeedle('');
    setChain([]);
    setOrigin([]);
    setKind([]);
    setSource([]);
    setAuthor([]);
    setFrom('');
    setTo('');
    setConflicts(false);
  };

  return (
    <div className="flex h-full min-h-0 flex-col gap-2 p-2 text-xs">
      <header className="-mx-2 -mt-2 grid gap-2 border-b border-hairline px-2 py-2">
        <SearchBox value={text} onChange={setText} />
        <div className="flex flex-wrap items-center gap-1.5">
          <MultiFilter title="Chain" value={chain} onChange={setChain} options={chains.map((entry) => ({ id: String(entry.chain_id), label: entry.name }))} />
          <MultiFilter title="Owner" value={origin} onChange={setOrigin} options={ORIGINS} />
          <MultiFilter title="Source kind" value={kind} onChange={setKind} options={LABEL_SOURCE_KINDS} />
          <MultiFilter title="Source" value={source} onChange={setSource} verbatim options={[...new Set([...source, ...(page?.sources ?? [])])].map((name) => ({ id: name, label: name }))} />
          <MultiFilter title="Author" value={author} onChange={setAuthor} verbatim options={(page?.authors ?? []).map((entry) => ({ id: entry.id, label: entry.name }))} />
          <DateFilter from={from} to={to} onChange={(nextFrom, nextTo) => { setFrom(nextFrom); setTo(nextTo); }} />
          <ConflictToggle active={conflicts} count={page?.conflicts ?? 0} onChange={setConflicts} />
          {filtered && <Button variant="ghost" className="ml-auto" onClick={clearFilters}>Clear filters</Button>}
        </div>
        <div className="flex min-h-6 flex-wrap items-center gap-2 text-text-muted">
          {page && page.writable.length > 0 && (
            <label className="flex cursor-pointer items-center gap-2 pl-2 text-text-secondary hover:text-text-primary">
              <input
                type="checkbox"
                className={cx('m-0 size-[14px] accent-accent', focusRing)}
                checked={chosen === page.writable.length}
                ref={(node) => { if (node) node.indeterminate = chosen > 0 && chosen < page.writable.length; }}
                onChange={(event) => toggle(page.writable, event.target.checked)}
              />
              <span>{`Select all ${formatCount(page.writable.length)} editable`}</span>
            </label>
          )}
          {page?.writable_truncated && <span>Only the first 5000 can be selected at once</span>}
          {loading && <span className="size-3 animate-spin rounded-full border border-hairline-strong border-t-accent" role="status" aria-label="Loading…" />}
          {page && <span className="ml-auto tabular-nums">{`${formatCount(page.total_labels)} labels on ${formatCount(total)} addresses`}</span>}
        </div>
      </header>

      {selected.size > 0 && (
        <BulkBar
          me={me}
          selected={[...selected.values()]}
          onClear={() => setSelected(new Map())}
          onDone={(items, failed) => {
            setSelected(new Map(items.filter((item) => failed.has(item.id)).map((item) => [item.id, item])));
            changed(items);
          }}
        />
      )}

      <FormError message={error} />

      <div className="grid min-h-0 flex-1 content-start gap-1.5 overflow-y-auto">
        {!page && loading && <p className="m-0 text-text-muted">Loading…</p>}
        {page && total === 0 && <p className="m-0 py-6 text-center text-text-muted">Nothing matches.</p>}
        {page?.groups.map((group) => (
          <Group
            key={`${group.chain_id}:${group.address}`}
            group={group}
            chain={chainName(group.chain_id)}
            selected={selected}
            onToggle={toggle}
            onFocusAddress={onFocusAddress}
            onChanged={() => changed([group])}
          />
        ))}
      </div>

      {total > PAGE && (
        <div className="flex items-center justify-between gap-2">
          <Button disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>Previous</Button>
          <span className="tabular-nums text-text-muted">{`${formatCount(offset + 1)}–${formatCount(Math.min(offset + PAGE, total))} of ${formatCount(total)}`}</span>
          <Button disabled={offset + PAGE >= total} onClick={() => setOffset(offset + PAGE)}>Next</Button>
        </div>
      )}
    </div>
  );
}

function Group({ group, chain, selected, onToggle, onFocusAddress, onChanged }: {
  group: LabelGroup;
  chain: string;
  selected: ReadonlyMap<string, WritableLabel>;
  onToggle: (items: WritableLabel[], on: boolean) => void;
  onFocusAddress: (address: string) => void;
  onChanged: () => void;
}) {
  const editable = group.labels
    .filter((row) => row.matched && row.own?.writable)
    .map((row) => ({ id: row.own!.id, chain_id: group.chain_id, address: group.address }));
  const all = editable.length > 0 && editable.every((item) => selected.has(item.id));

  return (
    <section className="grid gap-1 rounded-ui-sm border border-hairline px-2 py-1.5">
      <header className="flex flex-wrap items-center gap-2">
        <input type="checkbox" aria-label="Select the labels of this address" checked={all} disabled={editable.length === 0} onChange={(event) => onToggle(editable, event.target.checked)} />
        <button
          type="button"
          className={cx('cursor-pointer font-mono-ui text-xs text-text-primary hover:text-accent', focusRing)}
          title={displayAddress(group.address)}
          onClick={() => onFocusAddress(group.address)}
        >
          {shortAddress(displayAddress(group.address), 10, 8)}
        </button>
        <CopyAddress address={group.address} />
        <span className="text-[11px] text-text-muted">{chain}</span>
      </header>
      {group.labels.map((row, index) => row.own ? (
        <OwnRow
          key={row.own.id}
          label={row.own}
          versionCount={row.versions}
          dimmed={!row.matched}
          checked={selected.has(row.own.id)}
          onCheck={row.matched && row.own.writable ? (on) => onToggle([{ id: row.own!.id, chain_id: group.chain_id, address: group.address }], on) : undefined}
          onChanged={onChanged}
          marks={<MarkButtons chain={group.chain_id} address={group.address} value={row.own.value} />}
        />
      ) : row.provider ? (
        <ProvidedRow
          key={`${row.provider.source}:${row.provider.value}:${index}`}
          label={row.provider}
          dimmed={!row.matched}
          history={<MarkVersions chain={group.chain_id} address={group.address} value={row.provider.value} fallbackEvidence={row.provider.evidence} source={row.provider.source} fetchedAt={row.provider.fetched_at} />}
          versionCount={row.versions}
          evidence={<ProviderEvidence chain={group.chain_id} address={group.address} label={row.provider} />}
          marks={(
            <>
              <ProviderConfidence chain={group.chain_id} address={group.address} value={row.provider.value} />
              <MarkButtons chain={group.chain_id} address={group.address} value={row.provider.value} />
            </>
          )}
        />
      ) : null)}
    </section>
  );
}

function MarkButtons({ chain, address, value }: { chain: number; address: string; value: string }) {
  useLabelDisplay();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mark = labelMark(chain, address, value);
  const main = mark?.main ?? false;
  const hidden = mark?.hidden ?? false;

  const put = async (next: { main: boolean; hidden: boolean }) => {
    setBusy(true);
    setError(null);
    try {
      await setLabelMark({ chain_id: chain, address, value, confidence: mark?.confidence ?? null, evidence: mark?.evidence ?? null, ...next });
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <span className="flex flex-none items-center gap-0.5">
      {error && <span className="text-[11px] text-critical" role="alert">{error}</span>}
      <Button
        variant="ghost"
        icon
        aria-pressed={main}
        disabled={busy}
        aria-label={main ? 'Stop using as the address name' : 'Use as the address name'}
        title={main ? 'Stop using as the address name' : 'Use as the address name'}
        onClick={() => void put({ main: !main, hidden: false })}
      >
        <IconStar size={13} fill={main ? 'currentColor' : 'none'} />
      </Button>
      <Button
        variant="ghost"
        icon
        aria-pressed={hidden}
        disabled={busy}
        aria-label={hidden ? 'Show this label' : 'Hide this label everywhere but here'}
        title={hidden ? 'Show this label' : 'Hide this label everywhere but here'}
        onClick={() => void put({ main: false, hidden: !hidden })}
      >
        {hidden ? <IconEyeOff size={13} /> : <IconEye size={13} />}
      </Button>
    </span>
  );
}

function ProviderConfidence({ chain, address, value }: { chain: number; address: string; value: string }) {
  useLabelDisplay();
  const mark = labelMark(chain, address, value);

  return (
    <ConfidenceEdit
      value={mark?.confidence ?? 100}
      onSave={(next) => setLabelMark({
        chain_id: chain,
        address,
        value,
        main: mark?.main ?? false,
        hidden: mark?.hidden ?? false,
        confidence: next === 100 ? null : next,
        evidence: mark?.evidence ?? null,
      })}
    />
  );
}

function VersionsButton({ count, open, onClick }: { count: number; open: boolean; onClick: () => void }) {
  return (
    <Button variant="ghost" className="min-w-9 gap-0.5 px-1" aria-pressed={open} title={open ? 'Hide versions' : 'Versions'} aria-label={open ? 'Hide versions' : 'Versions'} onClick={onClick}>
      <IconHistory size={13} />
      {count > 1 && <span className="text-[10px] font-semibold tabular-nums text-accent">{count}</span>}
    </Button>
  );
}

function ProviderEvidence({ chain, address, label }: { chain: number; address: string; label: ProviderRow }) {
  useLabelDisplay();
  const mark = labelMark(chain, address, label.value);

  return (
    <EvidenceEdit
      value={mark?.evidence ?? label.evidence}
      onSave={(next) => setLabelMark({
        chain_id: chain,
        address,
        value: label.value,
        main: mark?.main ?? false,
        hidden: mark?.hidden ?? false,
        confidence: mark?.confidence ?? null,
        evidence: next && next !== label.evidence ? next : null,
      })}
    />
  );
}

function ProvidedRow({ label, dimmed, marks, evidence, history, versionCount }: { label: ProviderRow; dimmed: boolean; marks: ReactNode; evidence: ReactNode; history: ReactNode; versionCount: number }) {
  const [versions, setVersions] = useState(false);

  return (
    <div className={cx('grid gap-0.5 pl-5', dimmed && 'opacity-50')}>
      <div className="flex items-center gap-1.5">
      <span className={cx('min-w-0 flex-1 truncate font-medium', label.warning && 'text-critical')} title={label.warning ? 'A warning of the provider, not a name' : undefined} data-no-i18n>{label.warning ? `⚠ ${label.value}` : label.value}</span>
      <span className="max-w-[180px] flex-none truncate text-[11px] text-text-secondary" title={label.source} data-no-i18n>{label.source}</span>
      <span className="flex-none text-[11px] text-text-muted">{label.fetched_at === null ? '—' : formatRelative(label.fetched_at)}</span>
      <VersionsButton count={versionCount} open={versions} onClick={() => setVersions((current) => !current)} />
      {marks}
      </div>
      {evidence}
      {versions && history}
    </div>
  );
}

function OwnRow({ label, dimmed, checked, onCheck, onChanged, marks, versionCount }: {
  label: UserLabel;
  dimmed: boolean;
  checked: boolean;
  onCheck: ((on: boolean) => void) | undefined;
  onChanged: () => void;
  marks: ReactNode;
  versionCount: number;
}) {
  const [mode, setMode] = useState<'view' | 'edit' | 'versions'>('view');
  const [value, setValue] = useState(label.value);
  const [note, setNote] = useState(label.note);
  const [draft, setDraft] = useState<SourceDraft>(blankSource);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const edit = () => {
    setValue(label.value);
    setNote(label.note);
    setDraft(draftOf(label.source));
    setError(null);
    setMode('edit');
  };

  const save = async () => {
    const problem = sourceProblem(draft);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    try {
      await labelApi.update(label.id, value, note, undefined, sourceInput(draft));
      setMode('view');
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={cx('grid gap-1', dimmed && 'opacity-50')}>
      <div className="flex items-start gap-2">
        <input type="checkbox" className="mt-0.5" aria-label="Select label" checked={checked} disabled={!onCheck} onChange={(event) => onCheck?.(event.target.checked)} />
        <div className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate font-medium" data-no-i18n>{label.value}</span>
          {label.note && <span className="text-[11px] text-text-secondary" data-no-i18n>{label.note}</span>}
          <SourceLine source={label.source} compact />
          <EvidenceEdit
            value={label.source.evidence}
            onSave={label.writable ? async (next) => {
              await labelApi.update(label.id, label.value, label.note, undefined, { evidence: next });
              onChanged();
            } : undefined}
          />
        </div>
        <span className="flex flex-none flex-wrap items-center justify-end gap-1 text-[11px] text-text-muted">
          <span>{labelOwnerName(label)}</span>
          <span>{formatRelative(Date.parse(label.updated_at) / 1000)}</span>
          <ConfidenceEdit
            value={label.source.confidence}
            onSave={label.writable ? async (next) => {
              await labelApi.update(label.id, label.value, label.note, undefined, { confidence: next });
              onChanged();
            } : undefined}
          />
          {label.writable && (
            <Button variant="ghost" icon aria-pressed={mode === 'edit'} title="Edit" aria-label="Edit" onClick={mode === 'edit' ? () => setMode('view') : edit}>
              <IconPencil size={13} />
            </Button>
          )}
          <VersionsButton count={versionCount} open={mode === 'versions'} onClick={() => setMode(mode === 'versions' ? 'view' : 'versions')} />
          {marks}
        </span>
      </div>
      {mode === 'edit' && (
        <form
          className="grid gap-1.5 pl-5"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <Input className="h-8 text-xs" maxLength={64} aria-label="Label" value={value} autoFocus onChange={(event) => setValue(event.target.value)} />
          <Input className="h-8 text-xs" maxLength={500} aria-label="Note" placeholder="Note" value={note} onChange={(event) => setNote(event.target.value)} />
          <SourceFields value={draft} onChange={setDraft} compact />
          <div className="flex gap-2">
            <Button type="submit" variant="primary" disabled={busy || !value.trim()}>Save as new version</Button>
            <Button onClick={() => setMode('view')}>Cancel</Button>
          </div>
          <FormError message={error} />
        </form>
      )}
      {mode === 'versions' && (
        <div className="pl-5">
          <LabelVersions label={label} onChanged={onChanged} />
        </div>
      )}
    </div>
  );
}

function BulkBar({ me, selected, onClear, onDone }: {
  me: Me;
  selected: WritableLabel[];
  onClear: () => void;
  onDone: (items: WritableLabel[], failed: ReadonlySet<string>) => void;
}) {
  const [pending, setPending] = useState<Pending>(null);
  const [teams, setTeams] = useState<string[]>([]);
  const [scope, setScope] = useState('user');
  const [draft, setDraft] = useState<SourceDraft>(blankSource);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);

  const run = async () => {
    if (!pending) return;
    setBusy(true);
    setOutcome(null);
    try {
      let action: LabelBulkAction;
      if (pending === 'delete') action = { type: 'delete' };
      else if (pending === 'share') action = { type: 'share', team_ids: teams };
      else if (pending === 'move') action = { type: 'move', scope: scopeRequest(scope) };
      else {
        const problem = sourceProblem(draft);
        if (problem) throw new Error(problem);
        const input = sourceInput(draft);
        action = { type: 'source', source: { ...input, reference: input.reference || undefined, evidence: input.evidence || undefined } };
      }
      const result = await labelTableApi.bulk(selected.map((item) => item.id), action);
      if (result.failed.length > 0) {
        setOutcome(`${result.done} changed, ${result.failed.length} refused: ${result.failed[0].error}`);
      } else {
        setPending(null);
      }
      onDone(selected, new Set(result.failed.map((item) => item.id)));
    } catch (cause) {
      setOutcome(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const pick = (next: Pending) => {
    setPending((current) => (current === next ? null : next));
    setOutcome(null);
  };

  return (
    <div className="grid gap-1.5 rounded-ui-sm border border-hairline bg-plane px-2 py-1.5">
      <div className="flex flex-wrap items-center gap-1">
        <span className="mr-1 font-semibold">{`${formatCount(selected.length)} selected`}</span>
        <Button aria-pressed={pending === 'share'} onClick={() => pick('share')}>Share…</Button>
        <Button aria-pressed={pending === 'move'} onClick={() => pick('move')}>Change owner…</Button>
        <Button aria-pressed={pending === 'source'} onClick={() => pick('source')}>Change source…</Button>
        <Button aria-pressed={pending === 'delete'} className="text-critical" onClick={() => pick('delete')}>Delete</Button>
        <Button variant="ghost" className="ml-auto" onClick={onClear}>Clear selection</Button>
      </div>
      {pending === 'share' && (
        <>
          <ShareTeams scope="user" value={teams} onChange={setTeams} />
          <span className="text-[11px] text-text-muted">The chosen teams replace the current ones; choosing none stops sharing.</span>
        </>
      )}
      {pending === 'move' && (
        <>
          <ScopePicker me={me} value={scope} onChange={setScope} label="Who sees this label" />
          <span className="text-[11px] text-text-muted">Sharing with other teams is dropped when the owner changes.</span>
        </>
      )}
      {pending === 'source' && <SourceFields value={draft} onChange={setDraft} compact unset="—" />}
      {pending === 'delete' && <span className="text-[11px] text-critical">The label and all its versions are removed. This cannot be undone.</span>}
      {pending && (
        <div>
          <Button variant="primary" disabled={busy} onClick={() => void run()}>
            {pending === 'delete' ? 'Delete for good' : 'Apply'}
          </Button>
        </div>
      )}
      {outcome && <span className="text-[11px] text-critical" role="alert">{outcome}</span>}
    </div>
  );
}
