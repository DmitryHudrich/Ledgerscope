import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { ownerName, type CanvasInfo, type Me } from '../../api/account';
import { caseApi, type CaseComment, type CaseInfo, type CaseStatus } from '../../api/cases';
import { PRIORITY_TITLE, STATUS_TITLE } from '../../lib/caseLog';
import { formatRelative } from '../../lib/format';
import { oneOf, useStored } from '../../lib/stored';
import { useCasePreview } from '../../lib/useCasePreview';
import { IconSearch } from '../Icons';
import { Select } from '../registry/common';
import { Badge, Button, cx, focusRing } from '../ui';
import { overdue } from './CasePanel';
import { CaseSketch } from './CaseSketch';

type Filter = 'open' | CaseStatus | 'all';
type Order = 'updated' | 'due' | 'priority';

const FILTERS: Array<{ id: Filter; title: string }> = [
  { id: 'open', title: 'Not closed' },
  { id: 'new', title: STATUS_TITLE.new },
  { id: 'active', title: STATUS_TITLE.active },
  { id: 'paused', title: STATUS_TITLE.paused },
  { id: 'closed', title: STATUS_TITLE.closed },
  { id: 'all', title: 'All' },
];
const ORDERS: Array<{ id: Order; title: string }> = [
  { id: 'updated', title: 'Recently changed first' },
  { id: 'due', title: 'Closest due date first' },
  { id: 'priority', title: 'High priority first' },
];
const RANK = { high: 0, normal: 1, low: 2 } as const;
const HOVER_MS = 140;
const SHOWN_QUESTIONS = 3;

export const STATUS_DOT: Record<CaseStatus, string> = { new: 'bg-accent', active: 'bg-good', paused: 'bg-series-swap', closed: 'bg-text-muted' };

function fits(item: CaseInfo, filter: Filter): boolean {
  if (filter === 'all') return true;
  return filter === 'open' ? item.status !== 'closed' : item.status === filter;
}

function sorted(cases: CaseInfo[], order: Order): CaseInfo[] {
  const recent = (a: CaseInfo, b: CaseInfo) => Date.parse(b.updated_at) - Date.parse(a.updated_at);
  return [...cases].sort((a, b) => {
    if (order === 'due') return (a.due_on ?? '9999').localeCompare(b.due_on ?? '9999') || recent(a, b);
    if (order === 'priority') return RANK[a.priority] - RANK[b.priority] || recent(a, b);
    return recent(a, b);
  });
}

export function StatusMark({ status }: { status: CaseStatus }) {
  return (
    <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
      <span className={cx('size-2 flex-none rounded-full', STATUS_DOT[status])} aria-hidden="true" />
      <span>{STATUS_TITLE[status]}</span>
    </span>
  );
}

export function CaseGallery({ me, spaces, canvases, currentId, onOpen }: {
  me: Me;
  spaces: Array<{ id: string; title: string; named: boolean; cases: CaseInfo[] }>;
  canvases: CanvasInfo[];
  currentId: string | null;
  onOpen: (id: string) => void;
}) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useStored<Filter>('cases.filter', 'open', oneOf<Filter>(FILTERS.map((item) => item.id)));
  const [order, setOrder] = useStored<Order>('cases.order', 'updated', oneOf<Order>(ORDERS.map((item) => item.id)));
  const [looked, setLooked] = useState<string | null>(currentId);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const all = useMemo(() => spaces.flatMap((space) => space.cases), [spaces]);
  const needle = query.trim().toLowerCase();
  const found = useMemo(
    () => all.filter((item) => !needle || `#${item.number} ${item.title} ${item.description} ${item.assignee_name ?? ''}`.toLowerCase().includes(needle)),
    [all, needle],
  );
  const groups = useMemo(
    () => spaces
      .map((space) => ({ space, cases: sorted(found.filter((item) => space.cases.includes(item) && fits(item, filter)), order) }))
      .filter((group) => group.cases.length > 0),
    [filter, found, order, spaces],
  );
  const shown = groups.flatMap((group) => group.cases);
  const focus = shown.find((item) => item.id === looked) ?? shown[0] ?? null;

  const look = (id: string, wait: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setLooked(id), wait);
  };

  return (
    <div className="grid min-h-0 min-w-0 md:col-span-2 lg:grid-cols-[minmax(0,1fr)_minmax(340px,30%)]">
      <main className="min-w-0 p-5 md:overflow-y-auto">
        <div className="mb-5 grid gap-3">
          <form
            className="flex flex-wrap items-center gap-2"
            role="search"
            onSubmit={(event) => {
              event.preventDefault();
              if (needle && shown[0]) onOpen(shown[0].id);
            }}
          >
            <label className="flex h-9 min-w-[200px] flex-1 items-center gap-2 rounded-ui-sm border border-hairline bg-surface-1 px-3 text-text-muted focus-within:border-accent">
              <IconSearch size={15} />
              <input
                type="search"
                autoFocus
                aria-label="Find a case"
                className="h-full min-w-0 flex-1 bg-transparent text-[13px] text-text-primary outline-none placeholder:text-text-muted"
                placeholder="Number, title, description or person"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            <Select className="h-9" aria-label="Order of cases" value={order} onChange={(event) => setOrder(event.target.value as Order)}>
              {ORDERS.map((item) => <option key={item.id} value={item.id}>{item.title}</option>)}
            </Select>
          </form>
          <div className="flex flex-wrap gap-1.5" role="group" aria-label="Case status">
            {FILTERS.map((item) => {
              const count = found.filter((entry) => fits(entry, item.id)).length;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-pressed={filter === item.id}
                  className={cx(
                    'inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full border px-3 text-xs',
                    focusRing,
                    filter === item.id
                      ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-text-primary'
                      : 'border-hairline bg-transparent text-text-secondary hover:border-hairline-strong',
                    count === 0 && filter !== item.id && 'opacity-50',
                  )}
                  onClick={() => setFilter(item.id)}
                >
                  {item.id !== 'open' && item.id !== 'all' && <span className={cx('size-2 rounded-full', STATUS_DOT[item.id])} aria-hidden="true" />}
                  <span>{item.title}</span>
                  <span className="tabular-nums text-text-muted" data-no-i18n>{count}</span>
                </button>
              );
            })}
          </div>
        </div>
        {all.length === 0 && (
          <p className="mx-auto my-16 max-w-[380px] text-center text-[13px] text-text-muted">No cases yet. A case keeps several canvases, their comments and the log together.</p>
        )}
        {all.length > 0 && shown.length === 0 && (
          <div className="mx-auto my-16 grid justify-items-center gap-3 text-[13px] text-text-muted">
            <span>Nothing matches.</span>
            <Button className="h-7" onClick={() => { setQuery(''); setFilter('all'); }}>Show all cases</Button>
          </div>
        )}
        {groups.map(({ space, cases }) => (
          <section key={space.id} className="mb-7 grid gap-3">
            <h2 className="m-0 flex gap-2 text-[13px] font-semibold text-text-secondary">
              <span data-no-i18n={space.named || undefined}>{space.title}</span>
              <span className="font-normal text-text-muted" data-no-i18n>{cases.length}</span>
            </h2>
            <ul className="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-4 p-0">
              {cases.map((item) => (
                <li key={item.id} className="min-w-0">
                  <CaseCard
                    item={item}
                    userId={me.user.id}
                    looked={focus?.id === item.id}
                    current={item.id === currentId}
                    onOpen={() => onOpen(item.id)}
                    onLook={(wait) => look(item.id, wait)}
                    onLeave={() => window.clearTimeout(timer.current)}
                  />
                </li>
              ))}
            </ul>
          </section>
        ))}
      </main>
      <aside aria-label="Case preview" className="hidden min-w-0 overflow-y-auto border-l border-hairline bg-surface-1 lg:block">
        {focus && <CaseGlance key={focus.id} item={focus} me={me} canvases={canvases} onOpen={() => onOpen(focus.id)} />}
      </aside>
    </div>
  );
}

function CaseCard({ item, userId, looked, current, onOpen, onLook, onLeave }: {
  item: CaseInfo;
  userId: string;
  looked: boolean;
  current: boolean;
  onOpen: () => void;
  onLook: (wait: number) => void;
  onLeave: () => void;
}) {
  return (
    <button
      type="button"
      className={cx(
        'group grid h-full w-full cursor-pointer grid-rows-[auto_1fr] overflow-hidden rounded-ui-lg border bg-surface-1 p-0 text-left motion-safe:transition-[border-color,box-shadow,transform] motion-safe:duration-150 hover:shadow-panel motion-safe:hover:-translate-y-0.5',
        focusRing,
        looked ? 'border-accent' : 'border-hairline hover:border-hairline-strong',
      )}
      onClick={onOpen}
      onPointerEnter={(event) => event.pointerType === 'mouse' && onLook(HOVER_MS)}
      onPointerLeave={onLeave}
      onFocus={() => onLook(0)}
    >
      <CaseSketch userId={userId} caseId={item.id} className={cx('h-36 border-b border-hairline p-1.5', item.status === 'closed' && 'opacity-60 grayscale')} />
      <span className="grid content-start gap-2 p-3">
        <span className="flex items-center gap-2 text-[11px] text-text-muted">
          <StatusMark status={item.status} />
          {current && <span className="text-accent">Open now</span>}
          {item.open_checks > 0 && <span className="ml-auto rounded-full bg-[color-mix(in_srgb,var(--series-token)_16%,transparent)] px-2 py-px text-series-token"><span>To check</span> <span data-no-i18n>{item.open_checks}</span></span>}
        </span>
        <span className="line-clamp-2 break-words text-[14px] font-semibold leading-snug text-text-primary" data-no-i18n>
          <span className="font-normal text-text-muted">#{item.number}</span> {item.title}
        </span>
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-text-muted">
          <span>{`${item.canvases} canvases`}</span>
          {item.priority === 'high' && <span className="text-critical">{PRIORITY_TITLE.high}</span>}
          {item.due_on && <span className={overdue(item) ? 'text-critical' : undefined}>{`Due ${item.due_on}`}</span>}
          <span className="ml-auto" data-no-i18n>{formatRelative(Date.parse(item.updated_at) / 1000)}</span>
        </span>
      </span>
    </button>
  );
}

function Fact({ value, children }: { value: number | null; children: ReactNode }) {
  return (
    <div className="grid gap-0.5">
      <dd className="m-0 text-lg font-semibold tabular-nums" data-no-i18n>{value ?? '…'}</dd>
      <dt className="text-[11px] text-text-muted">{children}</dt>
    </div>
  );
}

function CaseGlance({ item, me, canvases, onOpen }: { item: CaseInfo; me: Me; canvases: CanvasInfo[]; onOpen: () => void }) {
  const { data, failed } = useCasePreview(me.user.id, item.id, true);
  const [comments, setComments] = useState<CaseComment[]>([]);
  useEffect(() => {
    if (item.open_checks === 0) return;
    let alive = true;
    caseApi.comments(item.id).then((found) => alive && setComments(found.filter((comment) => comment.check === 'open'))).catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [item.id, item.open_checks]);
  const titles = useMemo(() => new Map(canvases.filter((canvas) => canvas.case_id === item.id).map((canvas) => [canvas.id, canvas.title])), [canvases, item.id]);
  const checks = useMemo(() => {
    const open = new Map<string, number>();
    for (const comment of comments) if (comment.canvas_id) open.set(comment.canvas_id, (open.get(comment.canvas_id) ?? 0) + 1);
    return open;
  }, [comments]);

  return (
    <div className="grid gap-4 p-5">
      <CaseSketch userId={me.user.id} caseId={item.id} titles={titles} checks={checks} className="h-[min(38vh,320px)] rounded-ui-lg border border-hairline p-2" />
      <div className="grid gap-1.5">
        <h2 className="m-0 break-words text-lg font-semibold leading-snug" data-no-i18n><span className="font-normal text-text-muted">#{item.number}</span> {item.title}</h2>
        <div className="flex flex-wrap items-center gap-2 text-xs text-text-muted">
          <StatusMark status={item.status} />
          <span>{item.guest ? 'Shared with me' : ownerName(item.owner)}</span>
          {item.priority !== 'normal' && <Badge>{PRIORITY_TITLE[item.priority]}</Badge>}
        </div>
      </div>
      <Button variant="primary" className="h-9 text-[13px]" onClick={onOpen}>Open case</Button>
      <dl className="m-0 grid grid-cols-3 gap-2 border-y border-hairline py-3">
        <Fact value={item.canvases}>Canvases</Fact>
        <Fact value={data?.common ?? (failed ? 0 : null)}>Common addresses</Fact>
        <Fact value={item.open_checks}>To check</Fact>
      </dl>
      {(item.assignee_name || item.due_on) && (
        <div className="grid gap-1 text-xs">
          {item.assignee_name && <div className="flex justify-between gap-3"><span className="text-text-muted">Responsible</span><span className="min-w-0 truncate" data-no-i18n>{item.assignee_name}</span></div>}
          {item.due_on && <div className="flex justify-between gap-3"><span className="text-text-muted">Due date</span><span className={overdue(item) ? 'text-critical' : undefined} data-no-i18n>{item.due_on}</span></div>}
        </div>
      )}
      {item.status === 'closed' && item.resolution && (
        <section className="grid gap-1">
          <h3 className="m-0 text-xs font-semibold text-text-secondary">Outcome of the case</h3>
          <p className="m-0 line-clamp-6 whitespace-pre-wrap break-words text-xs" data-no-i18n>{item.resolution}</p>
        </section>
      )}
      {item.description && <p className="m-0 line-clamp-6 whitespace-pre-wrap break-words text-xs text-text-secondary" data-no-i18n>{item.description}</p>}
      {comments.length > 0 && (
        <section className="grid gap-2">
          <h3 className="m-0 text-xs font-semibold text-text-secondary">Open questions</h3>
          {comments.slice(0, SHOWN_QUESTIONS).map((comment) => (
            <div key={comment.id} className="grid gap-0.5 rounded-ui border border-hairline px-3 py-2 text-xs" data-no-i18n>
              <span className="line-clamp-3 break-words">{comment.body}</span>
              <span className="text-[11px] text-text-muted">{comment.author_name}</span>
            </div>
          ))}
        </section>
      )}
    </div>
  );
}
