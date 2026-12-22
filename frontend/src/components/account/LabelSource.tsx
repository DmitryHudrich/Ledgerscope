import { useCallback, useEffect, useState } from 'react';

import {
  LABEL_SOURCE_KINDS,
  labelApi,
  sourceKindName,
  type LabelSource,
  type LabelSourceInput,
  type LabelSourceKind,
  type LabelVersion,
  type UserLabel,
} from '../../api/account';
import { formatRelative } from '../../lib/format';
import { IconPencil } from '../Icons';
import { errorText } from '../Modal';
import { Button, Input, PercentSlider, cx } from '../ui';
import { Select } from '../registry/common';

export interface SourceDraft {
  kind: LabelSourceKind;
  name: string;
  reference: string;
  confidence: string;
  evidence?: string;
}

export function blankSource(): SourceDraft {
  return { kind: 'user', name: '', reference: '', confidence: '' };
}

export function draftOf(source: LabelSource): SourceDraft {
  return { kind: source.kind, name: source.name, reference: source.reference, confidence: String(source.confidence), evidence: source.evidence };
}

export function sourceInput(draft: SourceDraft): LabelSourceInput {
  const name = draft.name.trim();
  const confidence = draft.confidence.trim();
  return { kind: draft.kind, name: name || undefined, reference: draft.reference.trim(), confidence: confidence ? Number(confidence) : undefined, evidence: draft.evidence?.trim() };
}

export function sourceProblem(draft: SourceDraft): string | null {
  if (draft.kind !== 'user' && !draft.name.trim()) return 'Name the source this label came from.';
  return confidenceProblem(draft.confidence);
}

export function confidenceProblem(raw: string): string | null {
  const value = Number(raw.trim() || 100);
  if (!Number.isInteger(value) || value < 0 || value > 100) return 'Confidence is a whole number from 0 to 100.';
  return null;
}

const KIND_TONE: Record<LabelSourceKind, string> = {
  user: 'border-[color-mix(in_srgb,var(--accent)_40%,transparent)] text-accent',
  provider: 'border-[color-mix(in_srgb,var(--series-token)_45%,transparent)] text-series-token',
  agent: 'border-[color-mix(in_srgb,var(--good)_40%,transparent)] text-good',
  heuristic: 'border-hairline-strong text-text-secondary',
};

function safeUrl(reference: string): string | null {
  try {
    const url = new URL(reference);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
  } catch {
    return null;
  }
}

export function SourceKindTag({ kind }: { kind: LabelSourceKind }) {
  return (
    <span className={cx('rounded-full border px-[7px] py-px text-[10px] uppercase tracking-[0.06em]', KIND_TONE[kind])}>
      {sourceKindName(kind)}
    </span>
  );
}

export function SourceLine({ source, className, compact = false }: { source: LabelSource; className?: string; compact?: boolean }) {
  const link = source.reference ? safeUrl(source.reference) : null;
  return (
    <span className={cx('inline-flex min-w-0 flex-wrap items-center gap-1.5 text-[11px] text-text-secondary', className)}>
      <SourceKindTag kind={source.kind} />
      <span className="truncate" title={source.name}>{source.name || '—'}</span>
      {!compact && <span className="tabular-nums text-text-muted" title="Confidence">{`${source.confidence}%`}</span>}
      {source.reference && (link ? (
        <a
          href={link}
          target="_blank"
          rel="noopener noreferrer"
          className="max-w-[220px] truncate text-accent underline-offset-2 hover:underline"
          title={link}
        >
          {new URL(link).host}
        </a>
      ) : (
        <span className="max-w-[220px] truncate text-text-muted" title={source.reference}>{source.reference}</span>
      ))}
      {!compact && source.evidence && <span className="w-full break-words text-text-muted" data-no-i18n>{source.evidence}</span>}
    </span>
  );
}

export function SourceFields({ value, onChange, compact = false, unset = '100%' }: {
  value: SourceDraft;
  onChange: (next: SourceDraft) => void;
  compact?: boolean;
  unset?: string;
}) {
  const hint = LABEL_SOURCE_KINDS.find((entry) => entry.id === value.kind)?.hint;
  const namePlaceholder = value.kind === 'user'
    ? 'Who said so; empty means you'
    : value.kind === 'provider'
      ? 'Service, e.g. Arkham'
      : value.kind === 'agent'
        ? 'Agent name'
        : 'Heuristic and version';
  return (
    <div className="grid gap-1">
      <span className="text-[11px] text-text-secondary">Source</span>
      <div className={cx('grid gap-1.5', compact ? 'grid-cols-[minmax(0,130px)_minmax(0,1fr)]' : 'grid-cols-[minmax(0,160px)_minmax(0,1fr)]')}>
        <Select aria-label="Source kind" value={value.kind} onChange={(event) => onChange({ ...value, kind: event.target.value as LabelSourceKind })}>
          {LABEL_SOURCE_KINDS.map((entry) => (
            <option key={entry.id} value={entry.id}>{entry.label}</option>
          ))}
        </Select>
        <Input
          className="h-8 text-xs"
          aria-label="Source name"
          maxLength={64}
          placeholder={namePlaceholder}
          value={value.name}
          onChange={(event) => onChange({ ...value, name: event.target.value })}
        />
      </div>
      <label className="flex items-center gap-2 text-[11px] text-text-secondary">
        <span>Confidence</span>
        <PercentSlider
          className="min-w-0 max-w-[220px] flex-1"
          aria-label="Confidence"
          value={Number(value.confidence || 100)}
          onChange={(event) => onChange({ ...value, confidence: event.target.value })}
        />
        <span className="w-9 text-right tabular-nums">{value.confidence ? `${value.confidence}%` : unset}</span>
      </label>
      <Input
        className="h-8 text-xs"
        aria-label="Source reference"
        maxLength={500}
        placeholder="Link or reference: a report, a case number, a screenshot"
        value={value.reference}
        onChange={(event) => onChange({ ...value, reference: event.target.value })}
      />
      <Input
        className="h-8 text-xs"
        aria-label="Evidence"
        maxLength={1000}
        placeholder="Evidence; filled in by itself when the source is not a person"
        value={value.evidence ?? ''}
        onChange={(event) => onChange({ ...value, evidence: event.target.value })}
      />
      {hint && !compact && <span className="text-[10px] text-text-muted">{hint}</span>}
    </div>
  );
}

export function ConfidenceEdit({ value, onSave }: { value: number; onSave?: (next: number) => Promise<void> }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const tone = value >= 80 ? 'text-good' : value >= 50 ? 'text-series-token' : 'text-critical';

  if (!onSave) return <span className={cx('flex-none text-[11px] tabular-nums', tone)} title="Confidence">{`${value}%`}</span>;

  if (draft === null) {
    return (
      <Button variant="ghost" className={cx('w-10 px-0 tabular-nums', tone)} title="Edit confidence" aria-label="Edit confidence" onClick={() => { setError(null); setDraft(String(value)); }}>
        {`${value}%`}
      </Button>
    );
  }

  const save = async () => {
    const problem = confidenceProblem(draft);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    try {
      await onSave(Number(draft.trim() || 100));
      setDraft(null);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex flex-none items-center gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        event.stopPropagation();
        setDraft(null);
      }}
    >
      {error && <span className="text-[11px] text-critical" role="alert">{error}</span>}
      <PercentSlider className="w-28" autoFocus aria-label="Confidence" value={Number(draft)} onChange={(event) => setDraft(event.target.value)} />
      <span className="w-9 text-right text-[11px] tabular-nums">{`${draft}%`}</span>
      <Button type="submit" variant="primary" disabled={busy}>Save</Button>
      <Button variant="ghost" onClick={() => setDraft(null)}>Cancel</Button>
    </form>
  );
}

export function EvidenceEdit({ value, onSave }: { value: string; onSave?: (next: string) => Promise<void> }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (draft === null) {
    return (
      <span className="flex min-w-0 items-start gap-1 text-[11px] text-text-muted">
        <span className="flex-none">Evidence:</span>
        <span className="min-w-0 break-words" data-no-i18n>{value || '—'}</span>
        {onSave && (
          <Button variant="ghost" icon className="size-4" title="Edit evidence" aria-label="Edit evidence" onClick={() => { setError(null); setDraft(value); }}>
            <IconPencil size={11} />
          </Button>
        )}
      </span>
    );
  }

  const save = async () => {
    if (!onSave) return;
    setBusy(true);
    try {
      await onSave(draft.trim());
      setDraft(null);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex flex-wrap items-center gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        event.stopPropagation();
        setDraft(null);
      }}
    >
      <Input className="min-w-[200px] flex-1" maxLength={1000} autoFocus aria-label="Evidence" value={draft} onChange={(event) => setDraft(event.target.value)} />
      <Button type="submit" variant="primary" disabled={busy}>Save</Button>
      <Button variant="ghost" onClick={() => setDraft(null)}>Cancel</Button>
      {error && <span className="text-[11px] text-critical" role="alert">{error}</span>}
    </form>
  );
}

export function LabelVersions({ label, onChanged }: {
  label: UserLabel;
  onChanged: (next: UserLabel | null) => void;
}) {
  const [versions, setVersions] = useState<LabelVersion[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    try {
      setVersions(await labelApi.versions(label.id));
    } catch (cause) {
      setError(errorText(cause));
      setVersions([]);
    }
  }, [label.id]);

  useEffect(() => {
    void reload();
  }, [reload, label.updated_at]);

  const erase = async (version: LabelVersion) => {
    setBusy(true);
    setError(null);
    try {
      const { label: next } = await labelApi.deleteVersion(label.id, version.id);
      setConfirming(null);
      onChanged(next);
      if (next) await reload();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const restore = async (version: LabelVersion) => {
    setBusy(true);
    setError(null);
    try {
      const next = await labelApi.update(label.id, version.value, version.note, undefined, {
        kind: version.source.kind,
        name: version.source.name,
        reference: version.source.reference,
        confidence: version.source.confidence,
        evidence: version.source.evidence,
      });
      onChanged(next);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  if (versions === null) return <p className="m-0 text-[11px] text-text-muted">Loading versions…</p>;

  return (
    <div className="grid gap-1 border-l border-hairline pl-3">
      {versions.length === 0 && !error && <p className="m-0 text-[11px] text-text-muted">No versions kept.</p>}
      {versions.map((version, index) => (
        <div key={version.id} className="grid gap-0.5 rounded-ui-sm px-2 py-1.5 hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
          <div className="flex items-center gap-2">
            <span className="text-[10px] tabular-nums text-text-muted">v{versions.length - index}</span>
            <span className="min-w-0 flex-1 truncate text-xs font-medium">{version.value}</span>
            {version.current && <span className="text-[10px] uppercase tracking-[0.06em] text-accent">current</span>}
            {label.writable && confirming !== version.id && (
              <span className="flex gap-0.5">
                {!version.current && (
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy} onClick={() => void restore(version)}>Restore</Button>
                )}
                <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => setConfirming(version.id)}>Erase</Button>
              </span>
            )}
          </div>
          {confirming === version.id && (
            <div className="flex flex-wrap items-center gap-2 rounded-ui-sm border border-[color-mix(in_srgb,var(--critical)_45%,transparent)] px-2 py-1.5 text-[11px]">
              <span className="min-w-0 flex-1 text-critical">
                {versions.length === 1
                  ? 'This is the only version: erasing it removes the label. It cannot be undone.'
                  : version.current
                    ? 'The label falls back to the previous version. This cannot be undone.'
                    : 'The version is erased for good. This cannot be undone.'}
              </span>
              <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => void erase(version)}>Erase for good</Button>
              <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setConfirming(null)}>Keep</Button>
            </div>
          )}
          {version.note && <span className="text-[11px] text-text-secondary">{version.note}</span>}
          <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <SourceLine source={version.source} />
            <span className="text-[10px] text-text-muted">
              {`${version.changed_by_name} · ${formatRelative(Date.parse(version.created_at) / 1000)}`}
            </span>
          </div>
        </div>
      ))}
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
    </div>
  );
}
