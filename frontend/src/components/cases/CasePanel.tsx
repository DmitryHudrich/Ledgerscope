import { useCallback, useEffect, useState, type FormEvent } from 'react';

import { canEditTeam, canvasApi, ownerName, type CanvasInfo, type Me, type OwnerRequest } from '../../api/account';
import { caseApi, type CaseChange, type CaseComment, type CaseInfo, type CasePriority, type CaseStatus } from '../../api/cases';
import type { ChainInfo } from '../../api/types';
import { PRIORITY_TITLE, STATUS_TITLE } from '../../lib/caseLog';
import { shortAddress } from '../../lib/format';
import { oneOf, useStored } from '../../lib/stored';
import type { CaseData, OpenCase } from '../../lib/useCase';
import { FormError, errorText } from '../Modal';
import { Select } from '../registry/common';
import { Badge, Button, Input, cx, focusRing } from '../ui';
import { CommentForm, CommentItem } from './Comments';
import { LogList } from './LogList';

const STATUSES: CaseStatus[] = ['new', 'active', 'paused', 'closed'];
const PRIORITIES: CasePriority[] = ['low', 'normal', 'high'];
const TABS = [['canvases', 'Canvases'], ['comments', 'Comments'], ['shared', 'Common addresses'], ['details', 'Details'], ['log', 'Activity log']] as const;
type Tab = (typeof TABS)[number][0];
const SHOWN_SHARED = 100;

interface Props {
  me: Me;
  current: OpenCase;
  canvas: CanvasInfo | null;
  chains: ChainInfo[];
  onOpenCanvas: (canvas: string, focus: string | null) => void;
  onPlaced: (canvas: string, caseId: string | null) => void;
}

const textArea = cx('min-h-[56px] w-full resize-y rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 text-xs text-text-primary', focusRing);

function overdue(info: CaseInfo): boolean {
  return info.status !== 'closed' && info.due_on !== null && info.due_on < new Date().toLocaleDateString('sv-SE');
}

export function CasePanel(props: Props) {
  const { current } = props;
  if (!current.id) return <CaseList me={props.me} onPick={current.pick} />;
  return (
    <div className="grid gap-3 p-3">
      <Button variant="ghost" className="h-7 justify-self-start px-1.5 text-xs" onClick={() => current.pick(null)}>← All cases</Button>
      <FormError message={current.error} />
      {!current.data && !current.error && <p className="m-0 text-xs text-text-muted">Loading…</p>}
      {current.data && <CaseView key={current.data.info.id} {...props} data={current.data} />}
    </div>
  );
}

function CaseList({ me, onPick }: { me: Me; onPick: (id: string) => void }) {
  const [cases, setCases] = useState<CaseInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [title, setTitle] = useState('');
  const [owner, setOwner] = useState('');
  const [closed, setClosed] = useState(false);
  const [own, setOwn] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    caseApi.list().then((found) => alive && setCases(found)).catch((cause) => alive && setError(errorText(cause)));
    return () => {
      alive = false;
    };
  }, []);

  const create = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    const target: OwnerRequest = owner ? { kind: 'team', team_id: owner } : { kind: 'user' };
    try {
      onPick((await caseApi.create(target, title)).id);
    } catch (cause) {
      setError(errorText(cause));
      setBusy(false);
    }
  };

  const shown = (cases ?? []).filter((item) => closed || item.status !== 'closed');
  const hidden = (cases ?? []).length - shown.length;

  return (
    <div className="grid gap-3 p-3">
      <form className="grid gap-1.5" onSubmit={(event) => void create(event)}>
        <Input placeholder="Name of a new case" maxLength={160} value={title} onChange={(event) => setTitle(event.target.value)} />
        <div className="flex gap-1.5">
          <Select className="min-w-0 flex-1" aria-label="Whose case" value={owner} onChange={(event) => setOwner(event.target.value)}>
            <option value="">Personal</option>
            {me.teams.filter((team) => canEditTeam(team.role)).map((team) => <option key={team.id} value={team.id} data-no-i18n>{team.name}</option>)}
          </Select>
          <Button type="submit" variant="primary" className="h-[30px]" disabled={busy || !title.trim()}>Create case</Button>
        </div>
      </form>
      <FormError message={error} />
      {cases === null && !error && <p className="m-0 text-xs text-text-muted">Loading…</p>}
      {cases?.length === 0 && <p className="m-0 text-xs text-text-muted">No cases yet. A case keeps several canvases, their comments and the log together.</p>}
      <div className="grid gap-1">
        {shown.map((item) => (
          <button
            key={item.id}
            type="button"
            className={cx('grid cursor-pointer gap-1 rounded-ui-sm border border-hairline bg-transparent px-2.5 py-2 text-left hover:border-hairline-strong', focusRing)}
            onClick={() => onPick(item.id)}
          >
            <span className="break-words text-[13px] font-medium" data-no-i18n>#{item.number} {item.title}</span>
            <span className="flex flex-wrap items-center gap-1.5 text-[11px] text-text-muted">
              <Badge>{STATUS_TITLE[item.status]}</Badge>
              {item.priority !== 'normal' && <Badge>{PRIORITY_TITLE[item.priority]}</Badge>}
              <span>{ownerName(item.owner)}</span>
              {item.assignee_name && <span data-no-i18n>· {item.assignee_name}</span>}
              {item.due_on && <span className={overdue(item) ? 'text-critical' : undefined} data-no-i18n>· {item.due_on}</span>}
              {item.open_checks > 0 && <span className="text-series-token"><span>To check</span> <span data-no-i18n>{item.open_checks}</span></span>}
            </span>
          </button>
        ))}
      </div>
      {(hidden > 0 || closed) && <Button variant="ghost" className="h-7 justify-self-start px-2 text-xs" onClick={() => setClosed(!closed)}>{closed ? 'Hide closed' : 'Show closed'}</Button>}
      <Button variant="ghost" className="h-7 justify-self-start px-2 text-xs" aria-expanded={own} onClick={() => setOwn(!own)}>My activity log</Button>
      {own && <LogList load={caseApi.ownLog} />}
    </div>
  );
}

function CaseView({ me, current, canvas, chains, data, onOpenCanvas, onPlaced }: Props & { data: CaseData }) {
  const { info } = data;
  const [tab, setTab] = useStored<Tab>('case.tab', 'canvases', oneOf<Tab>(TABS.map(([id]) => id)));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [closing, setClosing] = useState<string | null>(null);
  const editable = info.access !== 'view';
  const manage = info.access === 'manage';
  const load = useCallback((before?: number) => caseApi.log(info.id, before), [info.id]);

  const attempt = async (work: () => Promise<unknown>): Promise<boolean> => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await current.reload();
      return true;
    } catch (cause) {
      setError(errorText(cause));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const change = (next: CaseChange) => attempt(() => caseApi.update(info.id, info.version, next));
  const go = (comment: CaseComment) => {
    const target = comment.canvas_id && data.canvases.some((item) => item.id === comment.canvas_id) ? comment.canvas_id : canvas?.id;
    if (target) onOpenCanvas(target, comment.address ?? comment.tx_hash);
  };
  const badges: Partial<Record<Tab, number>> = { canvases: data.canvases.length, comments: info.open_checks, shared: data.shared.size };

  return (
    <>
      <header className="grid gap-1.5">
        <h2 className="m-0 break-words text-sm font-semibold" data-no-i18n>#{info.number} {info.title}</h2>
        <div className="flex flex-wrap items-center gap-1.5">
          <Select
            aria-label="Case status"
            value={info.status}
            disabled={busy || !editable || (info.status === 'closed' && !manage)}
            onChange={(event) => {
              const status = event.target.value as CaseStatus;
              if (status === 'closed') setClosing(info.resolution);
              else void change({ status });
            }}
          >
            {STATUSES.map((status) => <option key={status} value={status} disabled={status === 'closed' && !manage}>{STATUS_TITLE[status]}</option>)}
          </Select>
          <span className="text-xs text-text-muted">{ownerName(info.owner)}</span>
        </div>
      </header>
      {closing !== null && (
        <form
          className="grid gap-1.5 rounded-ui-sm border border-hairline p-2"
          onSubmit={(event) => {
            event.preventDefault();
            void change({ status: 'closed', resolution: closing }).then((done) => done && setClosing(null));
          }}
        >
          <label className="grid gap-1 text-xs text-text-secondary">
            Outcome of the case
            <textarea className={textArea} autoFocus maxLength={10000} value={closing} onChange={(event) => setClosing(event.target.value)} />
          </label>
          <div className="flex gap-1.5">
            <Button type="submit" variant="primary" className="h-7 text-xs" disabled={busy || !closing.trim()}>Close the case</Button>
            <Button variant="ghost" className="h-7 text-xs" onClick={() => setClosing(null)}>Cancel</Button>
          </div>
        </form>
      )}
      {info.status === 'closed' && <p className="m-0 whitespace-pre-wrap break-words border-l-2 border-accent pl-2 text-xs" data-no-i18n>{info.resolution}</p>}
      <FormError message={error} />
      <div className="flex flex-wrap gap-x-1 border-b border-hairline" role="tablist">
        {TABS.map(([id, title]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            className={cx('-mb-px flex cursor-pointer gap-1 border-0 border-b-2 border-solid bg-transparent px-1.5 py-1 text-xs', focusRing, tab === id ? 'border-accent text-text-primary' : 'border-transparent text-text-secondary hover:text-text-primary')}
            onClick={() => setTab(id)}
          >
            <span>{title}</span>
            {(badges[id] ?? 0) > 0 && <span className="text-text-muted" data-no-i18n>{badges[id]}</span>}
          </button>
        ))}
      </div>
      {tab === 'canvases' && (
        <Canvases
          data={data}
          canvas={canvas}
          chains={chains}
          busy={busy}
          onOpen={(id) => onOpenCanvas(id, null)}
          onAttach={(id) => void attempt(async () => {
            await caseApi.attach(info.id, id);
            onPlaced(id, info.id);
          })}
          onDetach={(id) => void attempt(async () => {
            await caseApi.detach(info.id, id);
            onPlaced(id, null);
          })}
        />
      )}
      {tab === 'comments' && (
        <Comments data={data} me={me} canvas={canvas} onChanged={current.reload} onGo={go} />
      )}
      {tab === 'shared' && <Shared data={data} canvasId={canvas?.id ?? null} onOpen={onOpenCanvas} />}
      {tab === 'details' && (
        <Details
          key={info.version}
          data={data}
          busy={busy}
          onChange={change}
          onDelete={() => {
            if (!window.confirm(`Delete case “${info.title}” with its comments? The canvases stay.`)) return;
            const placed = data.canvases.map((item) => item.id);
            setBusy(true);
            caseApi.delete(info.id)
              .then(() => {
                placed.forEach((id) => onPlaced(id, null));
                current.pick(null);
              })
              .catch((cause) => {
                setError(errorText(cause));
                setBusy(false);
              });
          }}
        />
      )}
      {tab === 'log' && <LogList load={load} revision={current.revision} />}
    </>
  );
}

function Canvases({ data, canvas, chains, busy, onOpen, onAttach, onDetach }: {
  data: CaseData;
  canvas: CanvasInfo | null;
  chains: ChainInfo[];
  busy: boolean;
  onOpen: (id: string) => void;
  onAttach: (id: string) => void;
  onDetach: (id: string) => void;
}) {
  const { info } = data;
  const editable = info.access !== 'view' && info.status !== 'closed';
  const [free, setFree] = useState<CanvasInfo[]>([]);
  const [picked, setPicked] = useState('');

  useEffect(() => {
    if (!editable) return;
    let alive = true;
    canvasApi.list()
      .then((all) => alive && setFree(all.filter((item) => !item.case_id && item.access !== 'view' && item.owner.kind === info.owner.kind && item.owner.id === info.owner.id)))
      .catch(() => alive && setFree([]));
    return () => {
      alive = false;
    };
  }, [data, editable, info.owner.id, info.owner.kind]);

  const chosen = free.some((item) => item.id === picked) ? picked : free.find((item) => item.id === canvas?.id)?.id ?? free[0]?.id ?? '';

  return (
    <div className="grid gap-2">
      {data.canvases.length === 0 && <p className="m-0 text-xs text-text-muted">No canvases in this case yet.</p>}
      <ul className="m-0 grid list-none gap-1 p-0">
        {data.canvases.map((item) => {
          const active = item.id === canvas?.id;
          return (
            <li key={item.id} className={cx('flex items-center gap-1 rounded-ui-sm border', active ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_8%,transparent)]' : 'border-hairline')}>
              <button type="button" aria-current={active} className={cx('min-w-0 flex-1 cursor-pointer border-0 bg-transparent px-2 py-1.5 text-left', focusRing)} onClick={() => !active && onOpen(item.id)}>
                <span className="block truncate text-xs font-medium" data-no-i18n>{item.title}</span>
                <span className="block text-[11px] text-text-muted" data-no-i18n>{chains.find((chain) => chain.chain_id === item.chain_id)?.name ?? item.chain_id}</span>
              </button>
              {editable && item.access !== 'view' && (
                <Button variant="ghost" className="h-7 px-2 text-[11px]" disabled={busy} title="The canvas itself stays" onClick={() => onDetach(item.id)}>Take out</Button>
              )}
            </li>
          );
        })}
      </ul>
      {editable && free.length > 0 && (
        <div className="flex gap-1.5">
          <Select className="min-w-0 flex-1" aria-label="Canvas to add" value={chosen} onChange={(event) => setPicked(event.target.value)}>
            {free.map((item) => <option key={item.id} value={item.id} data-no-i18n>{item.title}</option>)}
          </Select>
          <Button className="h-[30px] text-xs" disabled={busy || !chosen} onClick={() => onAttach(chosen)}>Add canvas</Button>
        </div>
      )}
      {editable && free.length === 0 && <p className="m-0 text-[11px] text-text-muted">To add a canvas, save it for the same owner as this case.</p>}
    </div>
  );
}

function Comments({ data, me, canvas, onChanged, onGo }: {
  data: CaseData;
  me: Me;
  canvas: CanvasInfo | null;
  onChanged: () => Promise<void>;
  onGo: (comment: CaseComment) => void;
}) {
  const [only, setOnly] = useState(false);
  const [about, setAbout] = useState<'case' | 'canvas'>('case');
  const inCase = canvas !== null && data.canvases.some((item) => item.id === canvas.id);
  const shown = data.comments.filter((comment) => !only || comment.check === 'open');
  return (
    <div className="grid gap-2">
      {inCase && data.info.status !== 'closed' && (
        <Select aria-label="What the comment is about" value={about} onChange={(event) => setAbout(event.target.value as 'case' | 'canvas')}>
          <option value="case">About the whole case</option>
          <option value="canvas">About the open canvas</option>
        </Select>
      )}
      <CommentForm data={data} target={inCase && about === 'canvas' ? { canvas_id: canvas.id } : {}} onChanged={onChanged} />
      <Button variant="ghost" className="h-7 justify-self-start px-2 text-xs" aria-pressed={only} onClick={() => setOnly(!only)}>{only ? 'Show all comments' : 'Only unresolved'}</Button>
      {shown.length === 0 && <p className="m-0 text-xs text-text-muted">{only ? 'Nothing left to check.' : 'No comments yet.'}</p>}
      {shown.map((comment) => <CommentItem key={comment.id} comment={comment} data={data} me={me} onChanged={onChanged} onGo={comment.address || comment.tx_hash || comment.canvas_id ? onGo : undefined} />)}
    </div>
  );
}

function Shared({ data, canvasId, onOpen }: { data: CaseData; canvasId: string | null; onOpen: (canvas: string, address: string | null) => void }) {
  const rows = [...data.shared].sort(([, a], [, b]) => Number(b.includes(canvasId ?? '')) - Number(a.includes(canvasId ?? '')));
  return (
    <div className="grid gap-1">
      <p className="m-0 text-[11px] text-text-muted">Addresses found on two or more canvases of the case, by their last saved snapshots.</p>
      {rows.length === 0 && <p className="m-0 text-xs text-text-muted">No common addresses.</p>}
      {rows.slice(0, SHOWN_SHARED).map(([address, canvases]) => (
        <div key={address} className="grid gap-1 border-b border-hairline py-1.5 last:border-b-0">
          <span className="font-mono-ui text-xs" title={address} data-no-i18n>{shortAddress(address, 8, 6)}</span>
          <span className="flex flex-wrap gap-1">
            {data.canvases.filter((item) => canvases.includes(item.id)).map((item) => (
              <Button key={item.id} className={cx('h-6 max-w-full truncate px-1.5 text-[11px]', item.id === canvasId && 'border-accent')} data-no-i18n onClick={() => onOpen(item.id, address)}>{item.title}</Button>
            ))}
          </span>
        </div>
      ))}
      {rows.length > SHOWN_SHARED && <p className="m-0 text-[11px] text-text-muted">Only the first 100 are shown.</p>}
    </div>
  );
}

function Details({ data, busy, onChange, onDelete }: {
  data: CaseData;
  busy: boolean;
  onChange: (next: CaseChange) => Promise<boolean>;
  onDelete: () => void;
}) {
  const { info } = data;
  const [title, setTitle] = useState(info.title);
  const [description, setDescription] = useState(info.description);
  const [priority, setPriority] = useState(info.priority);
  const [assignee, setAssignee] = useState(info.assignee_id ?? '');
  const [due, setDue] = useState(info.due_on ?? '');
  const locked = info.access === 'view' || info.status === 'closed';
  const changed: CaseChange = {
    ...(title !== info.title && { title }),
    ...(description !== info.description && { description }),
    ...(priority !== info.priority && { priority }),
    ...(assignee !== (info.assignee_id ?? '') && { assignee_id: assignee || null }),
    ...(due !== (info.due_on ?? '') && { due_on: due || null }),
  };
  const gone = info.assignee_id && !data.people.some((person) => person.id === info.assignee_id);

  return (
    <form
      className="grid gap-2 text-xs text-text-secondary"
      onSubmit={(event) => {
        event.preventDefault();
        void onChange(changed);
      }}
    >
      <fieldset className="m-0 grid gap-2 border-0 p-0" disabled={locked || busy}>
        <label className="grid gap-1"><span>Title</span><Input maxLength={160} value={title} onChange={(event) => setTitle(event.target.value)} /></label>
        <label className="grid gap-1"><span>Description</span><textarea className={textArea} maxLength={10000} value={description} onChange={(event) => setDescription(event.target.value)} /></label>
        <label className="grid gap-1">
          <span>Priority</span>
          <Select value={priority} onChange={(event) => setPriority(event.target.value as CasePriority)}>
            {PRIORITIES.map((item) => <option key={item} value={item}>{PRIORITY_TITLE[item]}</option>)}
          </Select>
        </label>
        <label className="grid gap-1">
          <span>Responsible</span>
          <Select value={assignee} onChange={(event) => setAssignee(event.target.value)}>
            <option value="">Nobody</option>
            {gone && <option value={info.assignee_id ?? ''} data-no-i18n>{info.assignee_name}</option>}
            {data.people.map((person) => <option key={person.id} value={person.id} data-no-i18n>{person.name}</option>)}
          </Select>
        </label>
        <label className="grid gap-1"><span>Due date</span><Input type="date" value={due} onChange={(event) => setDue(event.target.value)} /></label>
      </fieldset>
      {!locked && <Button type="submit" variant="primary" disabled={busy || Object.keys(changed).length === 0 || !title.trim()}>Save</Button>}
      {info.access === 'manage' && <Button variant="ghost" className="text-critical" disabled={busy} onClick={onDelete}>Delete case</Button>}
    </form>
  );
}
