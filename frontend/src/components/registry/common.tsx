import { useEffect, useMemo, useState, type ReactNode, type SelectHTMLAttributes } from 'react';

import { canEditTeam, teamApi, type Me, type SharedTeam } from '../../api/account';
import type { CanvasContext } from '../../api/client';
import { useCanvasContext } from '../../lib/useCanvasContext';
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
import { Input, PercentSlider, cx, focusRing } from '../ui';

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
      : scope.kind === 'canvas'
        ? 'This canvas'
        : scope.kind === 'case'
          ? 'This case'
          : me.teams.find((team) => team.id === scope.id)?.name ?? 'Team';
  return <span className="text-[10px] uppercase tracking-[0.06em] text-text-muted">{text}</span>;
}

export interface ScopeOption {
  value: string;
  title: string;
  disabled?: string;
}

export function writableScopes(me: Me, canvas: CanvasContext | null = null): ScopeOption[] {
  return scopeOptions(me, canvas).filter((option) => !option.disabled);
}

export function scopeOptions(me: Me, canvas: CanvasContext | null = null): ScopeOption[] {
  const teams = me.teams.filter((team) => canEditTeam(team.role));
  return [
    canvas
      ? { value: 'canvas', title: 'This canvas only', disabled: canvas.writable ? undefined : 'you only view this canvas' }
      : { value: 'canvas', title: 'This canvas only', disabled: 'save the canvas first' },
    ...(canvas?.caseId ? [{ value: 'case', title: 'All canvases of the case', disabled: canvas.caseWritable ? undefined : 'you cannot change this case' }] : []),
    { value: 'user', title: 'Only me' },
    ...(teams.length > 0
      ? teams.map((team) => ({ value: team.id, title: `Team · ${team.name}` }))
      : [{ value: 'team', title: 'Team', disabled: me.teams.length > 0 ? 'you only view your teams' : 'join or create a team' }]),
    { value: 'global', title: 'Global · all teams', disabled: me.registry_curator ? undefined : 'registry curators only' },
  ];
}

export function scopeValue(scope: ScopeInfo): string {
  return scope.kind === 'team' ? (scope.id ?? 'user') : scope.kind;
}

export function useWritableScopes(me: Me | null): ScopeOption[] {
  const canvas = useCanvasContext();
  return useMemo(() => (me ? writableScopes(me, canvas) : []), [me, canvas]);
}

export function ScopePicker({ me, value, onChange, label = 'Who sees it', noCanvas = false }: {
  me: Me;
  value: string;
  onChange: (value: string) => void;
  label?: string;
  noCanvas?: boolean;
}) {
  const canvas = useCanvasContext();
  const options = useMemo(
    () => scopeOptions(me, canvas).filter((option) => !noCanvas || (option.value !== 'canvas' && option.value !== 'case')),
    [me, canvas, noCanvas],
  );
  useEffect(() => {
    if (!options.some((option) => option.value === value && !option.disabled)) onChange('user');
  }, [options, value, onChange]);
  return (
    <Select aria-label={label} value={value} onChange={(event) => onChange(event.target.value)}>
      {options.map((option) => (
        <option key={option.value} value={option.value} disabled={!!option.disabled}>
          {option.disabled ? `${option.title} — ${option.disabled}` : option.title}
        </option>
      ))}
    </Select>
  );
}

let directoryLoad: Promise<SharedTeam[]> | null = null;

export function loadTeamDirectory(fresh = false): Promise<SharedTeam[]> {
  if (!directoryLoad || fresh) {
    directoryLoad = teamApi.directory().catch((cause: unknown) => {
      directoryLoad = null;
      throw cause;
    });
  }
  return directoryLoad;
}

export function useTeamDirectory(): { teams: SharedTeam[] | null; error: string | null } {
  const [teams, setTeams] = useState<SharedTeam[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    loadTeamDirectory(true)
      .then((found) => { if (alive) setTeams(found); })
      .catch((cause: unknown) => { if (alive) setError(errorText(cause)); });
    return () => { alive = false; };
  }, []);
  return { teams, error };
}

export function shareable(scope: string): boolean {
  return scope !== 'canvas' && scope !== 'case' && scope !== 'global';
}

export function ShareTeams({ scope, value, onChange, label = 'Also visible to teams' }: {
  scope: string;
  value: string[];
  onChange: (teams: string[]) => void;
  label?: string;
}) {
  const { teams, error } = useTeamDirectory();
  const open = shareable(scope);
  useEffect(() => {
    if (!open && value.length > 0) onChange([]);
  }, [open, value, onChange]);
  if (!open) return null;
  const chosen = value.map((id) => teams?.find((team) => team.id === id) ?? { id, name: 'Team' });
  const rest = (teams ?? []).filter((team) => team.id !== scope && !value.includes(team.id));
  return (
    <div className="grid gap-1">
      <span className="text-[11px] text-text-secondary">{label}</span>
      <div className="flex flex-wrap items-center gap-1">
        {chosen.map((team) => (
          <span key={team.id} className="inline-flex items-center gap-1 rounded-full border border-hairline px-2 py-px text-[11px]">
            {team.name}
            <button
              type="button"
              className={cx('cursor-pointer text-text-muted hover:text-critical', focusRing)}
              aria-label={`Stop sharing with ${team.name}`}
              onClick={() => onChange(value.filter((id) => id !== team.id))}
            >
              ×
            </button>
          </span>
        ))}
        {teams === null && !error && <span className="text-[11px] text-text-muted">Loading teams…</span>}
        {error && <span className="text-[11px] text-critical">{error}</span>}
        {teams !== null && rest.length > 0 && (
          <Select
            className="h-7 text-xs"
            aria-label="Share with a team"
            value=""
            onChange={(event) => { if (event.target.value) onChange([...value, event.target.value]); }}
          >
            <option value="">{chosen.length > 0 ? 'Add a team…' : 'Share with a team…'}</option>
            {rest.map((team) => <option key={team.id} value={team.id}>{team.name}</option>)}
          </Select>
        )}
        {teams !== null && rest.length === 0 && chosen.length === 0 && (
          <span className="text-[11px] text-text-muted">No other teams on the server yet</span>
        )}
      </div>
    </div>
  );
}

export function SharedTags({ teams }: { teams: SharedTeam[] }) {
  if (teams.length === 0) return null;
  return (
    <span className="text-[11px] text-text-muted" title={teams.map((team) => team.name).join(', ')}>
      Shared with {teams.length === 1 ? teams[0].name : `${teams.length} teams`}
    </span>
  );
}

export const DEFAULT_PROVENANCE: ProvenanceRequest = { method: 'osint', confidence: 0.8, evidence: '' };

export const fieldGrid = 'grid grid-cols-[repeat(auto-fit,minmax(min(100%,150px),1fr))] gap-2';

export function Labeled({ title, className, children }: { title: string; className?: string; children: ReactNode }) {
  return (
    <div className={cx('grid min-w-0 content-start gap-0.5 [&>select]:w-full [&>select]:min-w-0', className)}>
      <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">{title}</span>
      {children}
    </div>
  );
}

export function ProvenanceFields({ value, onChange }: {
  value: ProvenanceRequest;
  onChange: (value: ProvenanceRequest) => void;
}) {
  return (
    <div className={fieldGrid}>
      <Labeled title="Method">
        <Select
          aria-label="Method"
          value={value.method}
          onChange={(event) => onChange({ ...value, method: event.target.value as ProvenanceRequest['method'] })}
        >
          {METHODS.map((method) => <option key={method} value={method}>{humanize(method)}</option>)}
        </Select>
      </Labeled>
      <Labeled title="Confidence">
        <span className="flex h-8 items-center gap-2 text-xs text-text-secondary">
          <PercentSlider
            className="min-w-0 flex-1"
            aria-label="Confidence"
            value={Math.round(value.confidence * 100)}
            onChange={(event) => onChange({ ...value, confidence: Number(event.target.value) / 100 })}
          />
          <span className="w-9 text-right tabular-nums">{Math.round(value.confidence * 100)}%</span>
        </span>
      </Labeled>
      <Labeled title="Evidence" className="col-span-full">
        <Input
          className="h-8 w-full text-xs"
          placeholder="Link, tx hash or a note"
          maxLength={2000}
          value={value.evidence}
          onChange={(event) => onChange({ ...value, evidence: event.target.value })}
        />
      </Labeled>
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

export interface BasisFact {
  id: string;
  entityId: string;
  entityName: string;
  field: string;
  label: string;
  value: string;
  matches: boolean;
}

export function useBasisFacts(entities: Array<{ id: string; name: string }>): { facts: BasisFact[]; loading: boolean } {
  const key = entities.map((entity) => entity.id).join('|');
  const [state, setState] = useState<{ key: string; facts: BasisFact[] }>({ key: '', facts: [] });
  useEffect(() => {
    let alive = true;
    const list = key ? key.split('|') : [];
    const names = new Map(entities.map((entity) => [entity.id, entity.name] as const));
    Promise.all([
      registryApi.fields().catch(() => []),
      ...list.map((id) => registryApi.entity(id).then((detail) => detail.facts.map((fact) => ({ fact, id })), () => [])),
    ]).then(([fields, ...groups]) => {
      if (!alive) return;
      const labels = new Map((fields as Array<{ key: string; label: string }>).map((field) => [field.key, field.label] as const));
      const flat = (groups as Array<Array<{ fact: { id: string; field: string; value: string | null; redacted: boolean }; id: string }>>).flat();
      const owners = new Map<string, Set<string>>();
      for (const { fact, id } of flat) {
        if (fact.value === null) continue;
        const valueKey = `${fact.field}|${fact.value.trim().toLowerCase()}`;
        owners.set(valueKey, new Set([...(owners.get(valueKey) ?? []), id]));
      }
      setState({
        key,
        facts: flat.map(({ fact, id }) => ({
          id: fact.id,
          entityId: id,
          entityName: names.get(id) ?? id,
          field: fact.field,
          label: labels.get(fact.field) ?? fact.field,
          value: fact.redacted || fact.value === null ? 'hidden from you' : fact.value,
          matches: fact.value !== null && (owners.get(`${fact.field}|${fact.value.trim().toLowerCase()}`)?.size ?? 0) > 1,
        })),
      });
    });
    return () => { alive = false; };
  }, [key]);
  return { facts: state.key === key ? state.facts : [], loading: state.key !== key };
}

export function BasisFactsPicker({ entities, value, onChange }: {
  entities: Array<{ id: string; name: string }>;
  value: string[];
  onChange: (ids: string[]) => void;
}) {
  const { facts, loading } = useBasisFacts(entities);
  const matching = facts.filter((fact) => fact.matches).map((fact) => fact.id);
  return (
    <div className="grid gap-1 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">Based on facts</span>
        {matching.length > 0 && (
          <button type="button" className={cx('cursor-pointer text-[11px] text-accent hover:underline', focusRing)} onClick={() => onChange([...new Set([...value, ...matching])])}>
            Pick the {matching.length} matching
          </button>
        )}
      </div>
      {loading && <span className="text-[11px] text-text-muted">Loading facts…</span>}
      {!loading && facts.length === 0 && <span className="text-[11px] text-text-muted">These entities have no facts yet. Describe the basis in the evidence field.</span>}
      {!loading && facts.length > 0 && (
        <div className="grid max-h-[160px] gap-0.5 overflow-y-auto">
          {facts.map((fact) => (
            <label key={fact.id} className="flex cursor-pointer items-center gap-1.5 text-[11px]">
              <input
                type="checkbox"
                className={cx('m-0 size-[13px] accent-accent', focusRing)}
                checked={value.includes(fact.id)}
                onChange={(event) => onChange(event.target.checked ? [...value, fact.id] : value.filter((id) => id !== fact.id))}
              />
              <span className="text-text-muted">{fact.entityName}</span>
              <span>{fact.label}:</span>
              <span className="min-w-0 truncate font-medium">{fact.value}</span>
              {fact.matches && <span className="rounded-full border border-accent px-1.5 text-[10px] text-accent">same value</span>}
            </label>
          ))}
        </div>
      )}
    </div>
  );
}
