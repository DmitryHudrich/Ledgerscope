import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react';

import { canEditTeam, canHandOver, canvasApi, type CanvasInfo, type Me, type OwnerRequest } from '../../api/account';
import { caseApi, type CanvasPreview, type CaseInfo } from '../../api/cases';
import type { ChainInfo } from '../../api/types';
import { formatRelative, shortAddress } from '../../lib/format';
import type { CaseData, OpenCase } from '../../lib/useCase';
import { HandOver } from '../account/HandOver';
import { FormError, errorText } from '../Modal';
import { IconClose } from '../Icons';
import { Button, Input, cx, focusRing } from '../ui';
import { CaseGallery, STATUS_DOT, StatusMark } from './CaseGallery';
import { CaseMap } from './CaseMap';
import { CaseView, overdue } from './CasePanel';
import { CommentItem } from './Comments';

const PERSONAL = 'personal';
const SHARED = 'shared';
const SHOWN_COMMON = 30;

interface Space {
  id: string;
  title: string;
  named: boolean;
  owner: OwnerRequest | null;
  cases: CaseInfo[];
  loose: CanvasInfo[];
}

interface Props {
  me: Me;
  current: OpenCase;
  canvas: CanvasInfo | null;
  chains: ChainInfo[];
  onOpenCanvas: (canvas: string, focus: string | null) => void;
  onPlaced: (canvas: string, caseId: string | null) => void;
  onHandedOver: (canvas: CanvasInfo) => void;
  notice: string | null;
  onClose: () => void;
}

function spacesOf(me: Me, cases: CaseInfo[], canvases: CanvasInfo[]): Space[] {
  const teams = new Set(me.teams.map((team) => team.id));
  const home = (owner: CanvasInfo['owner'], guest = false) => {
    if (!guest && owner.kind === 'team' && teams.has(owner.id)) return owner.id;
    return !guest && owner.kind === 'user' && owner.id === me.user.id ? PERSONAL : SHARED;
  };
  const mine = new Set(cases.map((item) => item.id));
  const space = (id: string, title: string, named: boolean, owner: OwnerRequest | null): Space => ({
    id,
    title,
    named,
    owner,
    cases: cases.filter((item) => home(item.owner, item.guest) === id),
    loose: canvases.filter((item) => !(item.case_id && mine.has(item.case_id)) && home(item.owner) === id),
  });
  return [
    ...me.teams.map((team) => space(team.id, team.name, true, canEditTeam(team.role) ? { kind: 'team', team_id: team.id } : null)),
    space(PERSONAL, 'Personal', false, { kind: 'user' }),
    space(SHARED, 'Shared with me', false, null),
  ];
}

export function CaseScreen(props: Props) {
  const { me, current, canvas, chains, onOpenCanvas, onPlaced, onHandedOver, notice, onClose } = props;
  const root = useRef<HTMLDivElement>(null);
  const [cases, setCases] = useState<CaseInfo[] | null>(null);
  const [canvases, setCanvases] = useState<CanvasInfo[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [closed, setClosed] = useState(false);
  const [creating, setCreating] = useState<string | null>(null);
  const [home, setHome] = useState(current.id === null);
  const [looseIn, setLooseIn] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(canvas?.id ?? null);
  const [previews, setPreviews] = useState<Map<string, CanvasPreview>>(new Map());
  const { data } = current;

  const reload = useCallback(async () => {
    try {
      const [nextCases, nextCanvases] = await Promise.all([caseApi.list(), canvasApi.list()]);
      setCases(nextCases);
      setCanvases(nextCanvases);
      setError(null);
    } catch (cause) {
      setCases((known) => known ?? []);
      setError(errorText(cause));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload, current.id, current.revision]);

  useEffect(() => {
    const before = document.activeElement;
    root.current?.focus();
    return () => {
      if (before instanceof HTMLElement) before.focus();
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      const emptySearch = event.target instanceof HTMLInputElement && event.target.type === 'search' && event.target.value === '';
      if ((event.target instanceof HTMLInputElement && !emptySearch) || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement) return;
      event.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onClose]);

  const caseId = data?.info.id ?? null;
  useEffect(() => {
    if (!caseId) return;
    let alive = true;
    caseApi.previews(caseId)
      .then((found) => alive && setPreviews(new Map(found.map((preview) => [preview.canvas_id, preview]))))
      .catch(() => alive && setPreviews(new Map()));
    return () => {
      alive = false;
    };
  }, [caseId, current.revision]);

  const spaces = useMemo(() => spacesOf(me, cases ?? [], canvases), [canvases, cases, me]);
  const loose = spaces.find((space) => space.id === looseIn) ?? null;
  const picked = data?.canvases.find((item) => item.id === selected) ?? null;
  const show = (id: string) => {
    setHome(false);
    setLooseIn(null);
    setSelected(null);
    current.pick(id);
  };
  const hidden = (cases ?? []).filter((item) => item.status === 'closed').length;

  return (
    <div
      ref={root}
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-label="Cases"
      className="fixed inset-0 z-40 grid grid-rows-[auto_minmax(0,1fr)] bg-plane text-text-primary outline-none"
      onKeyDown={(event) => event.stopPropagation()}
    >
      <header className="flex items-center gap-3 border-b border-hairline bg-surface-1 px-4 py-2">
        <h1 className="m-0 flex-1 text-sm font-semibold">Cases</h1>
        {notice && <span className="min-w-0 text-xs text-text-secondary" role="status">{notice}</span>}
        <Button variant="ghost" icon onClick={onClose} aria-label="Close"><IconClose /></Button>
      </header>
      <div className="grid min-h-0 grid-cols-1 overflow-y-auto md:grid-cols-[230px_minmax(0,1fr)_340px] md:overflow-hidden">
        <nav aria-label="Spaces" className="grid content-start gap-4 border-b border-hairline bg-surface-1 p-3 md:overflow-y-auto md:border-b-0 md:border-r">
          <FormError message={error} />
          {cases === null && <p className="m-0 text-xs text-text-muted">Loading…</p>}
          {cases !== null && (
            <NavItem active={home && !loose} onClick={() => { setLooseIn(null); setHome(true); }}>
              <span className="flex-1 font-medium">All cases</span>
              <span className="text-text-muted" data-no-i18n>{cases.length}</span>
            </NavItem>
          )}
          {cases !== null && spaces.map((space) => (
            <section key={space.id} className="grid gap-0.5">
              <div className="flex items-center gap-1">
                <h2 className="m-0 min-w-0 flex-1 truncate text-[11px] font-semibold uppercase tracking-[0.06em] text-text-muted" data-no-i18n={space.named || undefined}>{space.title}</h2>
                {space.owner && (
                  <Button variant="ghost" className="px-1.5" aria-label="Create case" title="Create case" aria-expanded={creating === space.id} onClick={() => setCreating(creating === space.id ? null : space.id)}>+</Button>
                )}
              </div>
              {creating === space.id && space.owner && (
                <NewCase
                  owner={space.owner}
                  onCreated={(id) => {
                    setCreating(null);
                    show(id);
                  }}
                />
              )}
              {space.cases.filter((item) => closed || item.status !== 'closed' || item.id === current.id).map((item) => (
                <NavItem key={item.id} active={!home && !loose && current.id === item.id} muted={item.status === 'closed'} onClick={() => show(item.id)}>
                  <span className={cx('size-1.5 flex-none rounded-full', STATUS_DOT[item.status])} aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate" title={item.title} data-no-i18n>#{item.number} {item.title}</span>
                  {item.open_checks > 0 && <span className="text-series-token" title="To check" data-no-i18n>{item.open_checks}</span>}
                </NavItem>
              ))}
              {(space.loose.length > 0 || space.id !== SHARED) && (
                <NavItem active={looseIn === space.id} onClick={() => setLooseIn(space.id)}>
                  <span className="min-w-0 flex-1 truncate">{space.id === SHARED ? 'Separate canvases' : 'Without a case'}</span>
                  <span className="text-text-muted" data-no-i18n>{space.loose.length}</span>
                </NavItem>
              )}
              {space.id === SHARED && space.loose.length === 0 && space.cases.length === 0 && <p className="m-0 px-2 text-xs text-text-muted">Nothing here yet.</p>}
            </section>
          ))}
          {hidden > 0 && <Button variant="ghost" className="justify-self-start" onClick={() => setClosed(!closed)}>{closed ? 'Hide closed' : 'Show closed'}</Button>}
        </nav>
        {loose ? (
          <main className="min-h-0 p-4 md:col-span-2 md:overflow-y-auto">
            <Loose
              space={loose}
              me={me}
              chains={chains}
              openId={canvas?.id ?? null}
              onOpen={(id) => onOpenCanvas(id, null)}
              onPlaced={(id, target) => {
                onPlaced(id, target);
                void reload();
                void current.reload();
              }}
              onHandedOver={(changed) => {
                onHandedOver(changed);
                void reload();
              }}
            />
          </main>
        ) : home ? (
          cases === null
            ? <p className="m-auto p-6 text-[13px] text-text-muted md:col-span-2">Loading…</p>
            : <CaseGallery me={me} spaces={spaces} canvases={canvases} currentId={current.id} onOpen={show} />
        ) : (
          <>
            <main className="grid min-h-[420px] min-w-0 grid-rows-[auto_minmax(0,1fr)] md:min-h-0">
              {data && <Summary info={data.info} />}
              {!data && (
                <p className="row-span-2 m-auto max-w-[340px] p-6 text-center text-[13px] text-text-muted">
                  {current.error ?? (current.id ? 'Loading…' : 'Pick a case on the left or start a new one.')}
                </p>
              )}
              {data && data.canvases.length === 0 && <p className="m-auto max-w-[340px] p-6 text-center text-[13px] text-text-muted">No canvases in this case yet.</p>}
              {data && data.canvases.length > 0 && (
                <div className="flex min-h-0 min-w-0 overflow-auto p-2">
                  <CaseMap
                    data={data}
                    chains={chains}
                    previews={previews}
                    openId={canvas?.id ?? null}
                    selected={picked?.id ?? null}
                    onSelect={setSelected}
                    onOpen={(item) => onOpenCanvas(item.id, null)}
                  />
                </div>
              )}
            </main>
            <aside className="min-w-0 border-t border-hairline bg-surface-1 md:overflow-y-auto md:border-l md:border-t-0">
              {data && picked && <CanvasSide data={data} canvas={picked} me={me} current={current} onOpen={onOpenCanvas} onSelect={setSelected} />}
              {data && !picked && (
                <div className="grid gap-3 p-3">
                  <CaseView key={data.info.id} me={me} current={current} canvas={canvas} chains={chains} data={data} onOpenCanvas={onOpenCanvas} onPlaced={onPlaced} onHandedOver={onHandedOver} />
                </div>
              )}
            </aside>
          </>
        )}
      </div>
    </div>
  );
}

function NavItem({ active, muted = false, onClick, children }: { active: boolean; muted?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-current={active || undefined}
      className={cx(
        'flex w-full cursor-pointer items-center gap-2 rounded-ui-sm border-0 px-2 py-1.5 text-left text-xs',
        focusRing,
        active ? 'bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-text-primary' : 'bg-transparent text-text-secondary hover:bg-[color-mix(in_srgb,var(--text-primary)_5%,transparent)]',
        muted && 'opacity-60',
      )}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function NewCase({ owner, onCreated }: { owner: OwnerRequest; onCreated: (id: string) => void }) {
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const create = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      onCreated((await caseApi.create(owner, title)).id);
    } catch (cause) {
      setError(errorText(cause));
      setBusy(false);
    }
  };
  return (
    <form className="grid gap-1 pb-1" onSubmit={(event) => void create(event)}>
      <div className="flex gap-1">
        <Input className="h-7 flex-1" autoFocus placeholder="Name of a new case" aria-label="Name of a new case" maxLength={160} value={title} onChange={(event) => setTitle(event.target.value)} />
        <Button type="submit" className="h-7" disabled={busy || !title.trim()}>Create</Button>
      </div>
      <FormError message={error} />
    </form>
  );
}

function Summary({ info }: { info: CaseInfo }) {
  return (
    <div className="grid gap-1 border-b border-hairline px-4 py-3">
      <h2 className="m-0 break-words text-base font-semibold" data-no-i18n>#{info.number} {info.title}</h2>
      <div className="flex flex-wrap items-center gap-2 text-xs text-text-muted">
        <StatusMark status={info.status} />
        {info.open_checks > 0 && <span className="text-series-token"><span>To check</span> <span data-no-i18n>{info.open_checks}</span></span>}
        {info.assignee_name && <span><span>Responsible</span> <span data-no-i18n>{info.assignee_name}</span></span>}
        {info.due_on && <span className={overdue(info) ? 'text-critical' : undefined} data-no-i18n>{info.due_on}</span>}
      </div>
      {info.description && <p className="m-0 line-clamp-3 max-w-[75ch] whitespace-pre-wrap break-words text-xs text-text-secondary" data-no-i18n>{info.description}</p>}
    </div>
  );
}

function CanvasSide({ data, canvas, me, current, onOpen, onSelect }: {
  data: CaseData;
  canvas: CanvasInfo;
  me: Me;
  current: OpenCase;
  onOpen: (canvas: string, focus: string | null) => void;
  onSelect: (id: string | null) => void;
}) {
  const others = data.canvases
    .filter((item) => item.id !== canvas.id)
    .map((item) => ({ item, addresses: [...data.shared].filter(([, ids]) => ids.includes(canvas.id) && ids.includes(item.id)).map(([address]) => address) }))
    .filter(({ addresses }) => addresses.length > 0)
    .sort((a, b) => b.addresses.length - a.addresses.length);
  const checks = data.comments.filter((comment) => comment.canvas_id === canvas.id && comment.check === 'open');
  return (
    <div className="grid gap-3 p-3">
      <Button variant="ghost" className="h-7 justify-self-start px-1.5 text-xs" onClick={() => onSelect(null)}>← About the case</Button>
      <div className="grid gap-0.5">
        <h2 className="m-0 break-words text-sm font-semibold" data-no-i18n>{canvas.title}</h2>
        <span className="text-[11px] text-text-muted" data-no-i18n>{formatRelative(Date.parse(canvas.updated_at) / 1000)}</span>
        {canvas.frozen && <span className="text-[11px] text-text-muted">Case closed, read only</span>}
      </div>
      <Button variant="primary" className="h-8" onClick={() => onOpen(canvas.id, null)}>Open canvas</Button>
      <section className="grid gap-2">
        <h3 className="m-0 text-[11px] font-semibold uppercase tracking-[0.06em] text-text-muted">Common addresses</h3>
        {others.length === 0 && <p className="m-0 text-xs text-text-muted">No common addresses with the other canvases of the case.</p>}
        {others.map(({ item, addresses }) => (
          <div key={item.id} className="grid gap-1 border-t border-hairline pt-1.5">
            <button type="button" className={cx('cursor-pointer truncate border-0 bg-transparent p-0 text-left text-xs text-accent', focusRing)} data-no-i18n onClick={() => onSelect(item.id)}>
              {item.title} · {addresses.length}
            </button>
            <div className="flex flex-wrap gap-1">
              {addresses.slice(0, SHOWN_COMMON).map((address) => (
                <Button key={address} className="px-1.5 font-mono-ui text-[11px]" title={address} data-no-i18n onClick={() => onOpen(canvas.id, address)}>{shortAddress(address, 6, 4)}</Button>
              ))}
            </div>
            {addresses.length > SHOWN_COMMON && <p className="m-0 text-[11px] text-text-muted">Only the first 30 are shown.</p>}
          </div>
        ))}
      </section>
      <section className="grid gap-2">
        <h3 className="m-0 text-[11px] font-semibold uppercase tracking-[0.06em] text-text-muted">To check</h3>
        {checks.length === 0 && <p className="m-0 text-xs text-text-muted">Nothing left to check.</p>}
        {checks.map((comment) => (
          <CommentItem key={comment.id} comment={comment} data={data} me={me} onChanged={current.reload} onGo={(target) => onOpen(canvas.id, target.address ?? target.tx_hash)} />
        ))}
      </section>
    </div>
  );
}

function Loose({ space, me, chains, openId, onOpen, onPlaced, onHandedOver }: {
  space: Space;
  me: Me;
  chains: ChainInfo[];
  openId: string | null;
  onOpen: (id: string) => void;
  onPlaced: (canvas: string, caseId: string) => void;
  onHandedOver: (canvas: CanvasInfo) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const targets = space.owner ? space.cases.filter((item) => item.status !== 'closed') : [];
  const place = async (canvas: string, target: string) => {
    setBusy(true);
    setError(null);
    try {
      await caseApi.attach(target, canvas);
      onPlaced(canvas, target);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="grid gap-3">
      <h2 className="m-0 text-base font-semibold">{space.id === SHARED ? 'Separate canvases' : 'Without a case'}</h2>
      <FormError message={error} />
      {space.loose.length === 0 && <p className="m-0 text-[13px] text-text-muted">Every canvas here is in a case.</p>}
      <ul className="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-3 p-0">
        {space.loose.map((item) => (
          <li key={item.id} className={cx('grid content-start gap-2 rounded-ui-sm border bg-surface-1 p-3', item.id === openId ? 'border-accent' : 'border-hairline')}>
            <div className="min-w-0">
              <span className="block truncate text-[13px] font-medium" title={item.title} data-no-i18n>{item.title}</span>
              <span className="block text-[11px] text-text-muted" data-no-i18n>{chains.find((chain) => chain.chain_id === item.chain_id)?.name ?? item.chain_id} · {formatRelative(Date.parse(item.updated_at) / 1000)}</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              <Button className="h-7" onClick={() => onOpen(item.id)}>Open</Button>
              {targets.length > 0 && (
                <select
                  className={cx('h-7 min-w-0 flex-1 cursor-pointer rounded-ui-sm border border-hairline bg-plane px-1.5 text-xs', focusRing)}
                  aria-label={`Case for ${item.title}`}
                  value=""
                  disabled={busy}
                  onChange={(event) => void place(item.id, event.target.value)}
                >
                  <option value="">Put into a case…</option>
                  {targets.map((target) => <option key={target.id} value={target.id} data-no-i18n>#{target.number} {target.title}</option>)}
                </select>
              )}
            </div>
            {canHandOver(item, me) && <HandOver canvas={item} me={me} onDone={onHandedOver} />}
          </li>
        ))}
      </ul>
    </div>
  );
}
