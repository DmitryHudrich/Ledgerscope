import { Fragment, useRef, useState } from 'react';

import type { Me } from '../../api/account';
import { caseApi, type CaseComment, type CheckState, type CommentTarget } from '../../api/cases';
import { displayAddress, toTronBase58, TRON_CHAINS } from '../../lib/chain';
import { formatRelative, shortHash } from '../../lib/format';
import type { CaseData, OpenCase } from '../../lib/useCase';
import { FormError, errorText } from '../Modal';
import { Badge, Button, Checkbox, cx, focusRing } from '../ui';

const MENTION = /(^|\s)@([^\s@]*)$/;
const MAX_SUGGESTED = 6;

export function addressOn(chain: number | null, address: string): string {
  if (chain === null) return displayAddress(address);
  return TRON_CHAINS.has(chain) ? toTronBase58(address) : address;
}

function MentionBox({ value, people, autoFocus, placeholder, onChange, onSubmit }: {
  value: string;
  people: CaseData['people'];
  autoFocus?: boolean;
  placeholder: string;
  onChange: (next: string) => void;
  onSubmit: () => void;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  const [caret, setCaret] = useState(0);
  const typed = value.slice(0, caret).match(MENTION);
  const found = typed
    ? people.filter((person) => person.name.toLowerCase().startsWith(typed[2].toLowerCase())).slice(0, MAX_SUGGESTED)
    : [];

  const insert = (name: string) => {
    if (!typed) return;
    const start = caret - typed[2].length;
    onChange(`${value.slice(0, start)}${name} ${value.slice(caret)}`);
    const next = start + name.length + 1;
    setCaret(next);
    window.requestAnimationFrame(() => {
      box.current?.focus();
      box.current?.setSelectionRange(next, next);
    });
  };

  return (
    <div className="grid gap-1">
      <textarea
        ref={box}
        className={cx('min-h-[56px] w-full resize-y rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 text-xs text-text-primary', focusRing)}
        value={value}
        maxLength={10000}
        autoFocus={autoFocus}
        placeholder={placeholder}
        onChange={(event) => {
          onChange(event.target.value);
          setCaret(event.target.selectionStart);
        }}
        onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) onSubmit();
        }}
      />
      {found.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {found.map((person) => (
            <Button key={person.id} className="h-6 px-1.5 text-[11px]" data-no-i18n onMouseDown={(event) => event.preventDefault()} onClick={() => insert(person.name)}>
              @{person.name}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}

function Body({ text, people }: { text: string; people: CaseData['people'] }) {
  const names = [...people].sort((a, b) => b.name.length - a.name.length).map((person) => person.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const parts = names.length > 0 ? text.split(new RegExp(`(@(?:${names.join('|')}))(?![\\p{L}\\p{N}_])`, 'u')) : [text];
  return (
    <p className="m-0 whitespace-pre-wrap break-words text-xs" data-no-i18n>
      {parts.map((part, index) => (index % 2 === 1 ? <b key={index} className="text-accent">{part}</b> : <Fragment key={index}>{part}</Fragment>))}
    </p>
  );
}

export function mentions(text: string, name: string): boolean {
  const at = text.indexOf(`@${name}`);
  return at >= 0 && !/[\p{L}\p{N}_]/u.test(text.charAt(at + name.length + 1));
}

export function CommentItem({ comment, data, me, onChanged, onGo }: {
  comment: CaseComment;
  data: CaseData;
  me: Me;
  onChanged: () => Promise<void>;
  onGo?: (comment: CaseComment) => void;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const [earlier, setEarlier] = useState<Array<{ body: string; replaced_at: string }> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const own = comment.author_id === me.user.id;
  const open = data.info.status !== 'closed';
  const canvas = data.canvases.find((item) => item.id === comment.canvas_id);
  const target = comment.address ? addressOn(comment.chain_id, comment.address) : comment.tx_hash;

  const attempt = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  const settle = (check: CheckState | null) => void attempt(() => caseApi.changeComment(data.info.id, comment.id, { check }));
  const save = () => {
    if (editing === null || !editing.trim()) return;
    void attempt(async () => {
      await caseApi.changeComment(data.info.id, comment.id, { body: editing });
      setEditing(null);
      setEarlier(null);
    });
  };

  return (
    <article className={cx('grid gap-1 rounded-ui-sm border px-2 py-1.5', comment.check === 'open' ? 'border-[color-mix(in_srgb,var(--series-token)_55%,transparent)]' : 'border-hairline')}>
      <header className="flex flex-wrap items-center gap-1.5 text-[11px] text-text-muted">
        <b className="font-semibold text-text-secondary" data-no-i18n>{comment.author_name}</b>
        <time dateTime={comment.created_at} title={new Date(comment.created_at).toLocaleString()} data-no-i18n>{formatRelative(Date.parse(comment.created_at) / 1000)}</time>
        {comment.check === 'open' && <Badge>To check</Badge>}
        {comment.check === 'resolved' && <Badge title={comment.resolved_by ?? undefined}>Resolved</Badge>}
        {!own && mentions(comment.body, me.user.name) && <Badge>Mentions you</Badge>}
        {comment.edited_at && (
          <button
            type="button"
            className={cx('cursor-pointer border-0 bg-transparent p-0 text-[11px] text-text-muted underline', focusRing)}
            onClick={() => {
              if (earlier) setEarlier(null);
              else void caseApi.commentVersions(data.info.id, comment.id).then(setEarlier).catch((cause) => setError(errorText(cause)));
            }}
          >
            edited
          </button>
        )}
      </header>
      {(target || canvas) && (
        <button
          type="button"
          disabled={!onGo}
          className={cx('min-w-0 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-[11px] text-accent disabled:cursor-default disabled:text-text-muted', focusRing)}
          title={target ?? undefined}
          data-no-i18n
          onClick={() => onGo?.(comment)}
        >
          {[target && shortHash(target), canvas?.title].filter(Boolean).join(' · ')}
        </button>
      )}
      {editing === null ? <Body text={comment.body} people={data.people} /> : (
        <>
          <MentionBox value={editing} people={data.people} autoFocus placeholder="Comment" onChange={setEditing} onSubmit={save} />
          <div className="flex gap-1">
            <Button className="h-6 px-2 text-[11px]" disabled={busy || !editing.trim()} onClick={save}>Save</Button>
            <Button variant="ghost" className="h-6 px-2 text-[11px]" onClick={() => setEditing(null)}>Cancel</Button>
          </div>
        </>
      )}
      {earlier?.map((version) => (
        <p key={version.replaced_at} className="m-0 whitespace-pre-wrap break-words border-l-2 border-hairline pl-2 text-[11px] text-text-muted" data-no-i18n>{version.body}</p>
      ))}
      <FormError message={error} />
      {open && editing === null && (
        <footer className="flex flex-wrap gap-1">
          {(own || data.info.access !== 'view') && (
            comment.check === 'open'
              ? <Button className="h-6 px-2 text-[11px]" disabled={busy} onClick={() => settle('resolved')}>Mark resolved</Button>
              : <Button variant="ghost" className="h-6 px-2 text-[11px]" disabled={busy} onClick={() => settle('open')}>{comment.check ? 'Check again' : 'Mark to check'}</Button>
          )}
          {own && <Button variant="ghost" className="h-6 px-2 text-[11px]" disabled={busy} onClick={() => setEditing(comment.body)}>Edit</Button>}
          {(own || data.info.access === 'manage') && (
            <Button
              variant="ghost"
              className="h-6 px-2 text-[11px] text-critical"
              disabled={busy}
              onClick={() => {
                if (window.confirm('Delete this comment? Its text stays in the activity log.')) void attempt(() => caseApi.deleteComment(data.info.id, comment.id));
              }}
            >
              Delete
            </Button>
          )}
        </footer>
      )}
    </article>
  );
}

export function CommentForm({ data, target, onChanged }: { data: CaseData; target: CommentTarget; onChanged: () => Promise<void> }) {
  const [body, setBody] = useState('');
  const [check, setCheck] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (data.info.status === 'closed') return <p className="m-0 text-xs text-text-muted">The case is closed, comments are off.</p>;

  const submit = async () => {
    if (!body.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      await caseApi.comment(data.info.id, body, check, target);
      setBody('');
      setCheck(false);
      await onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid gap-1.5">
      <MentionBox value={body} people={data.people} placeholder="Comment, @ to mention someone" onChange={setBody} onSubmit={() => void submit()} />
      <FormError message={error} />
      <div className="flex items-center justify-between gap-2">
        <Checkbox checked={check} onChange={(event) => setCheck(event.target.checked)}>To check</Checkbox>
        <Button className="h-7 px-2 text-xs" disabled={busy || !body.trim()} title="Ctrl+Enter" onClick={() => void submit()}>Comment</Button>
      </div>
    </div>
  );
}

export function TargetComments({ current, me, canvasId, chainId, address, txHash, onOpenCanvas }: {
  current: OpenCase;
  me: Me;
  canvasId: string | null;
  chainId: number;
  address?: string;
  txHash?: string;
  onOpenCanvas: (canvas: string, focus: string | null) => void;
}) {
  const data = current.data;
  if (!data) return null;
  const wanted = (address ?? txHash ?? '').toLowerCase();
  const found = data.comments.filter((comment) => comment.chain_id === chainId && (address ? comment.address : comment.tx_hash)?.toLowerCase() === wanted);
  const inCase = data.canvases.some((canvas) => canvas.id === canvasId);
  const elsewhere = address
    ? (data.shared.get(wanted) ?? []).filter((id) => id !== canvasId).flatMap((id) => data.canvases.filter((canvas) => canvas.id === id))
    : [];

  return (
    <section className="grid gap-2 border-t border-hairline px-3 py-3" aria-label="Case comments">
      <h3 className="m-0 flex gap-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-text-muted">
        <span>Case</span><span data-no-i18n>#{data.info.number} · {found.length}</span>
      </h3>
      {elsewhere.length > 0 && address && (
        <div className="flex flex-wrap items-center gap-1 text-xs text-text-secondary">
          <span>Also on canvases</span>
          {elsewhere.map((canvas) => (
            <Button key={canvas.id} className="h-6 max-w-full truncate px-1.5 text-[11px]" data-no-i18n onClick={() => onOpenCanvas(canvas.id, address)}>{canvas.title}</Button>
          ))}
        </div>
      )}
      {found.map((comment) => <CommentItem key={comment.id} comment={comment} data={data} me={me} onChanged={current.reload} />)}
      <CommentForm
        key={wanted}
        data={data}
        target={{ canvas_id: inCase && canvasId ? canvasId : undefined, chain_id: chainId, address, tx_hash: txHash }}
        onChanged={current.reload}
      />
    </section>
  );
}
