import { useEffect, useRef, useState } from 'react';

import { FOCUS_RULES, type FocusRule, type FocusScope, type FocusSettings, type LinkRule } from '../lib/focus';
import { formatCount } from '../lib/format';
import { IconFocus } from './Icons';
import { Button, Panel, Tooltip, cx, focusRing } from './ui';

interface Props {
  settings: FocusSettings;
  onChange: (next: FocusSettings) => void;
  bright: number | null;
  total: number;
  disabled: boolean;
  dimmedCount: number;
  selectedCount: number;
  onDimSelected: () => void;
  onUndimSelected: () => void;
  onClearDimmed: () => void;
  inline?: boolean;
}

const THRESHOLDS: Partial<Record<FocusRule, { key: 'connectedMin' | 'sharedMin'; min: number; max: number; unit: string }>> = {
  connected: { key: 'connectedMin', min: 1, max: 20, unit: 'nodes' },
  shared: { key: 'sharedMin', min: 1, max: 10, unit: 'roots' },
};

export function FocusControl({ settings, onChange, bright, total, disabled, dimmedCount, selectedCount, onDimSelected, onUndimSelected, onClearDimmed, inline = false }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const set = (change: Partial<FocusSettings>) => onChange({ ...settings, ...change });
  const toggleRule = (rule: FocusRule) => set({
    enabled: true,
    rules: settings.rules.includes(rule) ? settings.rules.filter((entry) => entry !== rule) : [...settings.rules, rule],
  });

  const shown = inline || open;

  return (
    <div ref={root} className="relative">
      {!inline && <Tooltip label={settings.enabled ? 'Focus is on' : 'Focus: fade the rest'} side="left" disabled={open}>
        <Button
          variant="ghost"
          icon
          aria-label="Focus"
          aria-expanded={open}
          aria-pressed={settings.enabled}
          disabled={disabled}
          onClick={() => setOpen(!open)}
        >
          <IconFocus />
        </Button>
      </Tooltip>}
      {shown && (
        <Panel
          className={cx(
            inline ? 'grid gap-3 border-0 p-3' : 'absolute right-[calc(100%+10px)] top-0 z-20 grid w-[280px] gap-3 p-3 [transition:background_150ms_ease,box-shadow_150ms_ease,border-color_150ms_ease]',
            inline ? 'bg-transparent shadow-none' : 'bg-surface-1 shadow-pop',
          )}
          aria-label="Focus settings"
        >
          <div className={'flex items-center gap-2'}>
            <span className="text-[10px] font-semibold uppercase tracking-[.08em] text-text-muted">Focus</span>
            {settings.enabled && bright !== null && (
              <span className="text-[11px] tabular-nums text-text-secondary">{formatCount(bright)} of {formatCount(total)} bright</span>
            )}
            <label className="ml-auto flex cursor-pointer items-center gap-1.5 text-xs">
              <input type="checkbox" className="accent-accent" checked={settings.enabled} onChange={(event) => set({ enabled: event.target.checked })} />
              On
            </label>
          </div>

          <div className={'flex rounded-ui-sm border border-hairline bg-plane p-0.5'} role="radiogroup" aria-label="What fades">
            {([['rules', 'Fade by rules'], ['chosen', 'Fade chosen nodes']] as Array<[FocusScope, string]>).map(([value, label]) => (
              <button
                key={value}
                type="button"
                role="radio"
                aria-checked={settings.scope === value}
                className={cx(
                  'h-6 flex-1 cursor-pointer rounded-[4px] px-2 text-[11px] font-medium',
                  settings.scope === value ? 'bg-surface-2 text-text-primary shadow-[0_1px_2px_rgba(0,0,0,0.12)]' : 'text-text-muted hover:text-text-primary',
                  focusRing,
                )}
                onClick={() => set({ enabled: true, scope: value })}
              >
                {label}
              </button>
            ))}
          </div>

          {settings.scope === 'chosen' && (
            <div className={'grid gap-1.5 rounded-ui-sm border border-hairline p-2 text-xs'}>
              <span className="text-text-secondary">
                {dimmedCount === 0 ? 'No node is chosen yet.' : `${formatCount(dimmedCount)} ${dimmedCount === 1 ? 'node fades' : 'nodes fade'} with their transactions.`}
              </span>
              <div className="flex flex-wrap gap-1">
                <Button className="h-7 px-2 text-[11px]" disabled={selectedCount === 0} onClick={() => { onDimSelected(); set({ enabled: true }); }}>
                  Fade {selectedCount > 0 ? formatCount(selectedCount) : ''} selected
                </Button>
                <Button variant="ghost" className="h-7 px-2 text-[11px]" disabled={selectedCount === 0} onClick={onUndimSelected}>Restore selected</Button>
                <Button variant="ghost" className="ml-auto h-7 px-2 text-[11px]" disabled={dimmedCount === 0} onClick={onClearDimmed}>Restore all</Button>
              </div>
              <span className="text-[10px] text-text-muted">Select nodes with a click, Shift-click or a drag box, then fade them.</span>
            </div>
          )}

          <div className={cx('grid gap-1', settings.scope === 'chosen' && 'hidden')}>
            <span className="text-[10px] font-medium uppercase tracking-[.07em] text-text-muted">Keep bright, any of</span>
            {FOCUS_RULES.map(({ rule, title, hint }) => {
              const threshold = THRESHOLDS[rule];
              const checked = settings.rules.includes(rule);
              return (
                <div key={rule} className="flex items-center gap-2 text-xs" title={hint}>
                  <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2">
                    <input type="checkbox" className="accent-accent" checked={checked} onChange={() => toggleRule(rule)} />
                    <span className="truncate">{title}</span>
                  </label>
                  {threshold && (
                    <label className={cx('flex items-center gap-1 text-[11px] text-text-muted', !checked && 'opacity-50')}>
                      ≥
                      <input
                        type="number"
                        min={threshold.min}
                        max={threshold.max}
                        value={settings[threshold.key]}
                        className={cx('h-6 w-10 rounded-[4px] border border-hairline bg-plane px-1 text-right text-xs tabular-nums text-text-primary', focusRing)}
                        onChange={(event) => {
                          const value = Math.min(threshold.max, Math.max(threshold.min, Math.round(Number(event.target.value) || threshold.min)));
                          set({ enabled: true, [threshold.key]: value });
                        }}
                      />
                      {threshold.unit}
                    </label>
                  )}
                </div>
              );
            })}
          </div>

          <div className={'grid gap-1'}>
            <span className="text-[10px] font-medium uppercase tracking-[.07em] text-text-muted">Transactions stay bright when</span>
            <div className="flex rounded-ui-sm border border-hairline bg-plane p-0.5" role="radiogroup" aria-label="Transactions stay bright when">
              {([['both', 'Both ends bright'], ['either', 'Either end bright']] as Array<[LinkRule, string]>).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={settings.links === value}
                  className={cx(
                    'h-6 flex-1 cursor-pointer rounded-[4px] px-2 text-[11px] font-medium',
                    settings.links === value ? 'bg-surface-2 text-text-primary shadow-[0_1px_2px_rgba(0,0,0,0.12)]' : 'text-text-muted hover:text-text-primary',
                    focusRing,
                  )}
                  onClick={() => set({ enabled: true, links: value })}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
          <p className={'m-0 text-[11px] leading-relaxed text-text-muted'}>{settings.scope === 'rules' ? 'Selected nodes and the one under the pointer stay bright.' : 'The node under the pointer stays bright.'}</p>
        </Panel>
      )}
    </div>
  );
}
