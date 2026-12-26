import { useCallback, useEffect, useState, type FormEvent } from 'react';

import { labelApi, labelOwnerName, type Me, type UserLabel } from '../../api/account';
import { labelTableApi } from '../../api/labelTable';
import { scopeRequest } from '../../api/registry';
import { ScopePicker, Select, ShareTeams, useWritableScopes } from '../registry/common';
import { errorText } from '../Modal';
import { Button, Input, PanelSection, PanelTitle, cx, focusRing } from '../ui';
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
import { isLabelHidden, useLabelDisplay } from '../../lib/labelDisplay';

interface Props {
  me: Me | null;
  chainId: number | null;
  address: string;
  readOnly: boolean;
  onSignIn: () => void;
  onChanged: (address: string, labels: UserLabel[]) => void;
}

export function NodeLabels({ me, chainId, address, readOnly, onSignIn, onChanged }: Props) {
  const [labels, setLabels] = useState<UserLabel[]>([]);
  const [value, setValue] = useState('');
  const [note, setNote] = useState('');
  const [owner, setOwner] = useState('user');
  const [shared, setShared] = useState<string[]>([]);
  const [editing, setEditing] = useState<string | null>(null);
  const [editValue, setEditValue] = useState('');
  const [editNote, setEditNote] = useState('');
  const [editSource, setEditSource] = useState<SourceDraft>(blankSource);
  const [source, setSource] = useState<SourceDraft>(blankSource);
  const [history, setHistory] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useLabelDisplay();
  const scopes = useWritableScopes(me);

  const reload = useCallback(async () => {
    if (!me || chainId === null) {
      setLabels([]);
      return [];
    }
    const next = await labelApi.list(chainId, [address]);
    setLabels(next);
    return next;
  }, [address, chainId, me]);

  useEffect(() => {
    setError(null);
    setEditing(null);
    setHistory(null);
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      onChanged(address, await reload());
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const raise = (label: UserLabel, scope: string) => attempt(async () => {
    const result = await labelTableApi.bulk([label.id], { type: 'move', scope: scopeRequest(scope) });
    if (result.failed.length > 0) throw new Error(result.failed[0].error);
  });
  const wider = (label: UserLabel) => {
    if (!label.writable || (label.owner.kind !== 'canvas' && label.owner.kind !== 'case')) return [];
    return scopes.filter(({ value: scope }) => scope !== 'canvas' && scope !== 'user' && scope !== label.owner.kind);
  };

  if (readOnly) return null;

  if (!me) {
    return (
      <PanelSection>
        <PanelTitle>Your labels</PanelTitle>
        <p className="m-0 text-xs text-text-secondary">
          <button type="button" className={cx('cursor-pointer text-accent underline-offset-2 hover:underline', focusRing)} onClick={onSignIn}>Sign in</button>{' '}
          to name this address for yourself or your team.
        </p>
      </PanelSection>
    );
  }

  const add = (event: FormEvent) => {
    event.preventDefault();
    if (chainId === null) return;
    void attempt(async () => {
      const problem = sourceProblem(source);
      if (problem) throw new Error(problem);
      await labelApi.create(chainId, address, value, note, scopeRequest(owner), shared, sourceInput(source));
      setValue('');
      setNote('');
    });
  };

  return (
    <PanelSection>
      <PanelTitle>Labels</PanelTitle>
      <div className="grid gap-1.5">
        {labels.filter((label) => !isLabelHidden(address, label.value, chainId)).map((label) => (
          <div key={label.id} className="group grid gap-0.5 rounded-ui-sm border border-hairline px-2 py-1.5">
            {editing === label.id ? (
              <form
                className="grid gap-1.5"
                onSubmit={(event) => {
                  event.preventDefault();
                  void attempt(async () => {
                    const problem = sourceProblem(editSource);
                    if (problem) throw new Error(problem);
                    await labelApi.update(label.id, editValue, editNote, undefined, sourceInput(editSource));
                    setEditing(null);
                  });
                }}
              >
                <Input className="h-7 text-xs" maxLength={64} value={editValue} autoFocus aria-label="Label" onChange={(event) => setEditValue(event.target.value)} />
                <Input className="h-7 text-xs" maxLength={500} placeholder="Note" aria-label="Note" value={editNote} onChange={(event) => setEditNote(event.target.value)} />
                <SourceFields value={editSource} onChange={setEditSource} compact />
                <div className="flex gap-1.5">
                  <Button type="submit" className="h-7 px-2 text-xs" disabled={busy || !editValue.trim()}>Save</Button>
                  <Button variant="ghost" className="h-7 px-2 text-xs" onClick={() => setEditing(null)}>Cancel</Button>
                </div>
              </form>
            ) : (
              <div className="flex items-center gap-2">
                <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{label.value}</span>
                <span className="text-[10px] uppercase tracking-[0.06em] text-text-muted">{labelOwnerName(label)}</span>
                <span className="flex gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100">
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setHistory(history === label.id ? null : label.id)}>Versions</Button>
                  {label.writable && (
                    <>
                      <Button
                        variant="ghost"
                        className="h-6 px-1.5 text-[11px]"
                        onClick={() => {
                          setEditing(label.id);
                          setEditValue(label.value);
                          setEditNote(label.note);
                          setEditSource(draftOf(label.source));
                        }}
                      >
                        Edit
                      </Button>
                      <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => void attempt(() => labelApi.delete(label.id))}>Delete</Button>
                    </>
                  )}
                </span>
              </div>
            )}
            {label.note && editing !== label.id && <span className="text-[11px] text-text-secondary">{label.note}</span>}
            {editing !== label.id && <SourceLine source={label.source} />}
            {editing !== label.id && wider(label).length > 0 && (
              <Select
                className="h-6 justify-self-start px-1 text-[11px]"
                aria-label={`Raise ${label.value} to a wider level`}
                title="The source and the versions stay with the label"
                value=""
                disabled={busy}
                onChange={(event) => void raise(label, event.target.value)}
              >
                <option value="">Raise to…</option>
                {wider(label).map((scope) => <option key={scope.value} value={scope.value}>{scope.title}</option>)}
              </Select>
            )}
            {history === label.id && (
              <LabelVersions
                label={label}
                onChanged={(next) => {
                  if (!next) setHistory(null);
                  void attempt(async () => undefined);
                }}
              />
            )}
          </div>
        ))}
        <form className="grid gap-1.5" onSubmit={add}>
          <div className="flex gap-1.5">
            <Input className="h-8 min-w-0 flex-1 text-xs" placeholder="Add a label" maxLength={64} value={value} onChange={(event) => setValue(event.target.value)} />
            <Button type="submit" className="h-8" disabled={busy || !value.trim() || chainId === null}>Add</Button>
          </div>
          {value.trim() && (
            <>
              <Input className="h-8 text-xs" placeholder="Note, optional" maxLength={500} value={note} onChange={(event) => setNote(event.target.value)} />
              <SourceFields value={source} onChange={setSource} compact />
              <ScopePicker me={me} value={owner} onChange={setOwner} label="Who sees this label" />
              <ShareTeams scope={owner} value={shared} onChange={setShared} />
            </>
          )}
        </form>
        {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      </div>
    </PanelSection>
  );
}
