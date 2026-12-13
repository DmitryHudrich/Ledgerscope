import { useEffect, useState, type SelectHTMLAttributes } from 'react';

import { canEditTeam, type Me } from '../../api/account';
import {
  KIND_TITLE,
  METHODS,
  humanize,
  registryApi,
  type Entity,
  type ProvenanceRequest,
  type Risk,
  type ScopeInfo,
} from '../../api/registry';
import { errorText } from '../Modal';
import { Input, cx, focusRing } from '../ui';

export const selectClass = cx(
  'h-8 cursor-pointer rounded-ui-sm border border-hairline bg-plane px-2 text-xs hover:border-hairline-strong',
  focusRing,
);

export function Select({ className, ...props }: SelectHTMLAttributes<HTMLSelectElement>) {
  return <select className={cx(selectClass, className)} {...props} />;
}

const RISK_TONE: Record<Risk, string> = {
  none: 'text-text-muted border-hairline',
  low: 'text-good border-[color-mix(in_srgb,var(--good)_40%,transparent)]',
  medium: 'text-series-token border-[color-mix(in_srgb,var(--series-token)_45%,transparent)]',
  high: 'text-critical border-[color-mix(in_srgb,var(--critical)_45%,transparent)]',
  severe: 'text-critical border-critical bg-[color-mix(in_srgb,var(--critical)_12%,transparent)] font-semibold',
};

export function RiskBadge({ risk, className }: { risk: Risk | null; className?: string }) {
  if (!risk) return null;
  return (
    <span className={cx('rounded-full border px-[7px] py-px text-[10px] uppercase tracking-[0.06em]', RISK_TONE[risk], className)}>
      {risk === 'none' ? 'no risk' : `${risk} risk`}
    </span>
  );
}

export function ScopeTag({ scope, me }: { scope: ScopeInfo; me: Me }) {
  const text = scope.kind === 'global'
    ? 'Global'
    : scope.kind === 'user'
      ? 'Only me'
      : me.teams.find((team) => team.id === scope.id)?.name ?? 'Team';
  return <span className="text-[10px] uppercase tracking-[0.06em] text-text-muted">{text}</span>;
}

export function writableScopes(me: Me): Array<{ value: string; title: string }> {
  return [
    { value: 'user', title: 'Only me' },
    ...me.teams.filter((team) => canEditTeam(team.role)).map((team) => ({ value: team.id, title: `Team · ${team.name}` })),
    ...(me.registry_curator ? [{ value: 'global', title: 'Global registry' }] : []),
  ];
}

export function scopeValue(scope: ScopeInfo): string {
  return scope.kind === 'team' ? (scope.id ?? 'user') : scope.kind;
}

export function ScopePicker({ me, value, onChange, label = 'Who sees it' }: {
  me: Me;
  value: string;
  onChange: (value: string) => void;
  label?: string;
}) {
  const scopes = writableScopes(me);
  if (scopes.length < 2) return null;
  return (
    <Select aria-label={label} value={value} onChange={(event) => onChange(event.target.value)}>
      {scopes.map((scope) => <option key={scope.value} value={scope.value}>{scope.title}</option>)}
    </Select>
  );
}

export const DEFAULT_PROVENANCE: ProvenanceRequest = { method: 'osint', confidence: 0.8, evidence: '' };

export function ProvenanceFields({ value, onChange }: {
  value: ProvenanceRequest;
  onChange: (value: ProvenanceRequest) => void;
}) {
  return (
    <div className="flex flex-wrap gap-1.5">
      <div className="flex min-w-0 flex-1 basis-[11rem] gap-1.5">
        <Select
          className="h-7 min-w-0 flex-1 text-xs"
          aria-label="Method"
          value={value.method}
          onChange={(event) => onChange({ ...value, method: event.target.value as ProvenanceRequest['method'] })}
        >
          {METHODS.map((method) => <option key={method} value={method}>{humanize(method)}</option>)}
        </Select>
        <label className="flex h-7 items-center gap-1.5 rounded-ui-sm border border-hairline bg-plane px-2 text-xs text-text-secondary" title="Confidence">
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            className="w-14 accent-accent"
            value={value.confidence}
            onChange={(event) => onChange({ ...value, confidence: Number(event.target.value) })}
          />
          <span className="w-8 text-right tabular-nums">{Math.round(value.confidence * 100)}%</span>
        </label>
      </div>
      <Input
        className="h-7 min-w-0 flex-1 basis-[11rem] text-xs"
        placeholder="Evidence: link, tx hash or a note"
        maxLength={2000}
        value={value.evidence}
        onChange={(event) => onChange({ ...value, evidence: event.target.value })}
      />
    </div>
  );
}

export function useDebounced<T>(value: T, ms = 250): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

export function EntityPicker({ placeholder = 'Find an entity', exclude, onPick, onCreate }: {
  placeholder?: string;
  exclude?: string;
  onPick: (entity: Entity) => void;
  onCreate?: (name: string) => void;
}) {
  const [text, setText] = useState('');
  const [found, setFound] = useState<Entity[]>([]);
  const [error, setError] = useState<string | null>(null);
  const needle = useDebounced(text.trim());

  useEffect(() => {
    if (!needle) {
      setFound([]);
      return;
    }
    let live = true;
    registryApi.entities({ search: needle, limit: 8 })
      .then((page) => { if (live) setFound(page.items.filter((entity) => entity.id !== exclude)); })
      .catch((cause) => { if (live) setError(errorText(cause)); });
    return () => { live = false; };
  }, [needle, exclude]);

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-1">
      <Input className="h-8 text-xs" placeholder={placeholder} value={text} onChange={(event) => { setText(event.target.value); setError(null); }} />
      {(found.length > 0 || (onCreate && needle)) && (
        <div className="grid max-h-48 gap-px overflow-y-auto rounded-ui-sm border border-hairline bg-plane p-1">
          {found.map((entity) => (
            <button
              key={entity.id}
              type="button"
              className={cx('flex cursor-pointer items-center gap-2 rounded-ui-sm px-2 py-1 text-left text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)]', focusRing)}
              onClick={() => { onPick(entity); setText(''); }}
            >
              <span className="min-w-0 flex-1 truncate">{entity.name}</span>
              <span className="text-[10px] text-text-muted">{KIND_TITLE[entity.kind]}</span>
              <RiskBadge risk={entity.risk} />
            </button>
          ))}
          {onCreate && needle && (
            <button
              type="button"
              className={cx('cursor-pointer rounded-ui-sm px-2 py-1 text-left text-xs text-accent hover:bg-[color-mix(in_srgb,var(--accent)_8%,transparent)]', focusRing)}
              onClick={() => { onCreate(needle); setText(''); }}
            >
              Create “{needle}”
            </button>
          )}
        </div>
      )}
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
    </div>
  );
}

export function percent(value: number): string {
  return `${Math.round(value * 100)}%`;
}
