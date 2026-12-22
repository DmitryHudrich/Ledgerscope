import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';

import { IconChevron, IconClose, IconSearch } from '../Icons';
import { Button, Input, cx, focusRing } from '../ui';

const SEARCHABLE_FROM = 9;

const chipClass = 'inline-flex h-6 items-center rounded-full border text-[11px] [transition:background_120ms_ease,border-color_120ms_ease]';
const idleChip = 'border-hairline bg-surface-2 text-text-secondary hover:border-hairline-strong hover:text-text-primary';
const activeChip = 'border-[color-mix(in_srgb,var(--accent)_45%,transparent)] bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-accent';

export function SearchBox({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  return (
    <label className="flex h-8 items-center gap-2 rounded-ui-sm border border-hairline bg-plane px-2.5 text-text-muted [transition:border-color_120ms_ease,box-shadow_120ms_ease] hover:border-hairline-strong focus-within:border-accent focus-within:shadow-[0_0_0_3px_color-mix(in_srgb,var(--accent)_22%,transparent)]">
      <IconSearch />
      <input
        className="h-full min-w-0 flex-1 bg-transparent text-[13px] text-text-primary outline-none placeholder:text-text-muted"
        aria-label="Search"
        placeholder="Search label, note, source or address"
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
      {value && (
        <Button variant="ghost" icon className="size-5" aria-label="Clear search" onClick={() => onChange('')}>
          <IconClose size={11} />
        </Button>
      )}
    </label>
  );
}

function Chip({ title, summary, onClear, children }: {
  title: string;
  summary: ReactNode;
  onClear: () => void;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const [flip, setFlip] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const active = summary !== null;

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      setOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (!open) {
      setFlip(false);
      return;
    }
    const bounds = root.current?.parentElement?.getBoundingClientRect();
    const anchor = root.current?.getBoundingClientRect();
    if (bounds && anchor && menu.current) setFlip(anchor.left + menu.current.offsetWidth > bounds.right);
  }, [open]);

  return (
    <div ref={root} className="relative">
      <div className={cx(chipClass, active ? activeChip : idleChip)}>
        <button
          type="button"
          className={cx('flex h-full cursor-pointer items-center gap-1 rounded-full pl-2.5', active ? 'pr-1' : 'pr-2', focusRing)}
          aria-expanded={open}
          onClick={() => setOpen((current) => !current)}
        >
          <span className={cx(active && 'opacity-70')}>{title}</span>
          {active ? <span className="max-w-[150px] truncate font-semibold">{summary}</span> : <IconChevron size={10} />}
        </button>
        {active && (
          <button
            type="button"
            className={cx('mr-0.5 grid size-5 cursor-pointer place-items-center rounded-full opacity-70 hover:bg-[color-mix(in_srgb,var(--accent)_22%,transparent)] hover:opacity-100', focusRing)}
            aria-label={`Reset ${title}`}
            onClick={() => {
              onClear();
              setOpen(false);
            }}
          >
            <IconClose size={10} />
          </button>
        )}
      </div>
      {open && (
        <div
          ref={menu}
          role="group"
          aria-label={title}
          className={cx('absolute top-full z-30 mt-1.5 w-max min-w-[180px] max-w-[280px] rounded-ui-sm border border-hairline-strong bg-surface-2 p-1 shadow-pop', flip ? 'right-0' : 'left-0')}
        >
          {children}
        </div>
      )}
    </div>
  );
}

export function MultiFilter<T extends string>({ title, options, value, onChange, verbatim }: {
  title: string;
  options: Array<{ id: T; label: string }>;
  value: T[];
  onChange: (value: T[]) => void;
  verbatim?: boolean;
}) {
  const [needle, setNeedle] = useState('');
  const only = value.length === 1 ? options.find((option) => option.id === value[0])?.label ?? value[0] : null;
  const shown = options.filter((option) => option.label.toLowerCase().includes(needle.trim().toLowerCase()));
  const raw = verbatim ? true : undefined;

  return (
    <Chip
      title={title}
      summary={value.length === 0 ? null : only !== null
        ? <span data-no-i18n={raw}>{only}</span>
        : <span className="tabular-nums">{value.length}</span>}
      onClear={() => onChange([])}
    >
      {options.length >= SEARCHABLE_FROM && (
        <Input className="mb-1 w-full" aria-label="Search" placeholder="Search" value={needle} autoFocus onChange={(event) => setNeedle(event.target.value)} />
      )}
      <div className="grid max-h-60 content-start overflow-y-auto">
        {shown.length === 0 && <span className="px-2 py-1 text-[12px] text-text-muted">Nothing matches.</span>}
        {shown.map((option) => (
          <label key={option.id} className="flex cursor-pointer items-center gap-2 rounded-ui-sm px-2 py-1 text-[12px] text-text-secondary hover:bg-[color-mix(in_srgb,var(--text-primary)_7%,transparent)] has-[:checked]:text-text-primary">
            <input
              type="checkbox"
              className={cx('m-0 size-[14px] flex-none accent-accent', focusRing)}
              checked={value.includes(option.id)}
              onChange={(event) => onChange(event.target.checked ? [...value, option.id] : value.filter((id) => id !== option.id))}
            />
            <span className="truncate" data-no-i18n={raw}>{option.label}</span>
          </label>
        ))}
      </div>
    </Chip>
  );
}

const PRESETS = [
  { label: 'Last 24 hours', days: 1 },
  { label: 'Last 7 days', days: 7 },
  { label: 'Last 30 days', days: 30 },
];

function daysAgo(days: number): string {
  const at = new Date();
  at.setDate(at.getDate() - days);
  const two = (part: number) => String(part).padStart(2, '0');
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
}

export function DateFilter({ from, to, onChange }: { from: string; to: string; onChange: (from: string, to: string) => void }) {
  return (
    <Chip
      title="Changed"
      summary={from || to ? <span className="tabular-nums" data-no-i18n>{`${from || '…'} – ${to || '…'}`}</span> : null}
      onClear={() => onChange('', '')}
    >
      <div className="grid gap-1.5 p-1">
        <div className="flex gap-1">
          {PRESETS.map((preset) => (
            <Button key={preset.days} aria-pressed={!to && from === daysAgo(preset.days)} onClick={() => onChange(daysAgo(preset.days), '')}>
              {preset.label}
            </Button>
          ))}
        </div>
        <label className="flex items-center justify-between gap-2 text-[11px] text-text-muted">
          <span>Changed from</span>
          <Input className="w-[140px]" type="date" value={from} max={to || undefined} onChange={(event) => onChange(event.target.value, to)} />
        </label>
        <label className="flex items-center justify-between gap-2 text-[11px] text-text-muted">
          <span>Changed until</span>
          <Input className="w-[140px]" type="date" value={to} min={from || undefined} onChange={(event) => onChange(from, event.target.value)} />
        </label>
      </div>
    </Chip>
  );
}

export function ConflictToggle({ active, count, onChange }: { active: boolean; count: number; onChange: (active: boolean) => void }) {
  return (
    <button
      type="button"
      className={cx(
        chipClass,
        'cursor-pointer gap-1.5 px-2.5',
        active
          ? 'border-[color-mix(in_srgb,var(--critical)_55%,transparent)] bg-[color-mix(in_srgb,var(--critical)_14%,transparent)] text-critical'
          : idleChip,
        focusRing,
      )}
      aria-pressed={active}
      onClick={() => onChange(!active)}
    >
      <span className={cx('size-1.5 rounded-full', count > 0 ? 'bg-critical' : 'bg-text-muted')} aria-hidden="true" />
      <span>Conflicts only</span>
      {count > 0 && <span className="font-semibold tabular-nums text-critical">{count}</span>}
    </button>
  );
}
