import type { ReactNode } from 'react';

import { Checkbox, PanelSection, PanelTitle, cx, focusRing } from './ui';

export interface DisplayModeOption {
  id: string;
  title: string;
  hint: string;
  icon: ReactNode;
}

export interface LabelModeOption {
  id: string;
  title: string;
  hint: string;
}

interface Toggle {
  id: string;
  label: string;
  hint: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}

interface Props {
  enabled: boolean;
  modes: DisplayModeOption[];
  mode: string;
  onModeChange: (id: string) => void;
  labels: LabelModeOption[];
  labelMode: string;
  onLabelModeChange: (id: string) => void;
  toggles: Toggle[];
  layoutToggles: Toggle[];
  markToggles: Toggle[];
  entityToggles: Toggle[];
  addressForm?: { hex: boolean; onChange: (hex: boolean) => void };
}

function Segmented({ items, value, onChange, disabled }: {
  items: Array<{ id: string; title: string; hint: string }>;
  value: string;
  onChange: (id: string) => void;
  disabled?: boolean;
}) {
  return (
    <div className="grid grid-flow-col auto-cols-fr gap-px overflow-hidden rounded-ui-sm border border-hairline bg-hairline" role="radiogroup">
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="radio"
          aria-checked={value === item.id}
          title={item.hint}
          disabled={disabled}
          className={cx(
            'h-6 cursor-pointer px-1.5 text-[11px] disabled:cursor-default disabled:opacity-45',
            focusRing,
            value === item.id ? 'bg-[color-mix(in_srgb,var(--accent)_16%,transparent)] font-medium text-accent' : 'bg-plane text-text-secondary hover:bg-surface-2',
          )}
          onClick={() => onChange(item.id)}
        >
          {item.title}
        </button>
      ))}
    </div>
  );
}

function ToggleList({ toggles }: { toggles: Toggle[] }) {
  return (
    <div className="grid">
      {toggles.map((toggle) => (
        <div key={toggle.id} title={toggle.hint}>
          <Checkbox checked={toggle.checked} disabled={toggle.disabled} onChange={(event) => toggle.onChange(event.target.checked)}>
            {toggle.label}
          </Checkbox>
        </div>
      ))}
    </div>
  );
}

export function DisplayPanel({ enabled, modes, mode, onModeChange, labels, labelMode, onLabelModeChange, toggles, layoutToggles, markToggles, entityToggles, addressForm }: Props) {
  return (
    <PanelSection className="border-b-0 px-3 py-4">
      <PanelTitle>View settings</PanelTitle>
      {!enabled && <p className="mb-3 mt-0 text-xs text-text-muted">Build a graph to change how it is displayed.</p>}
      <div className="grid gap-4">
        <section className="grid gap-1.5">
          <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">Display</h4>
          <div className="grid gap-1">
            {modes.map((item) => (
              <button
                key={item.id}
                type="button"
                disabled={!enabled}
                aria-pressed={mode === item.id}
                className={cx(
                  'flex cursor-pointer items-center gap-2 rounded-ui-sm border px-2 py-1.5 text-left disabled:cursor-default disabled:opacity-45',
                  focusRing,
                  mode === item.id ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_10%,transparent)]' : 'border-hairline hover:border-hairline-strong hover:bg-surface-2',
                )}
                onClick={() => onModeChange(item.id)}
              >
                <span className={cx('flex size-4 flex-none items-center justify-center', mode === item.id ? 'text-accent' : 'text-text-muted')}>{item.icon}</span>
                <span className="grid min-w-0">
                  <span className={cx('text-xs', mode === item.id ? 'font-medium text-accent' : 'text-text-primary')}>{item.title}</span>
                  <span className="text-[11px] leading-snug text-text-muted">{item.hint}</span>
                </span>
              </button>
            ))}
          </div>
        </section>
        <section className="grid gap-1.5">
          <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">Labels</h4>
          <Segmented items={labels} value={labelMode} onChange={onLabelModeChange} disabled={!enabled} />
        </section>
        <section className="grid gap-0.5">
          <h4 className="m-0 mb-1 text-[10px] uppercase tracking-[0.07em] text-text-muted">Time axis</h4>
          <ToggleList toggles={layoutToggles.map((toggle) => ({ ...toggle, disabled: toggle.disabled || !enabled }))} />
        </section>
        <section className="grid gap-0.5">
          <h4 className="m-0 mb-1 text-[10px] uppercase tracking-[0.07em] text-text-muted">Edges and motion</h4>
          <ToggleList toggles={toggles.map((toggle) => ({ ...toggle, disabled: toggle.disabled || !enabled }))} />
        </section>
        <section className="grid gap-0.5">
          <h4 className="m-0 mb-1 text-[10px] uppercase tracking-[0.07em] text-text-muted">Marks</h4>
          <ToggleList toggles={markToggles.map((toggle) => ({ ...toggle, disabled: toggle.disabled || !enabled }))} />
        </section>
        {entityToggles.length > 0 && (
          <section className="grid gap-0.5">
            <h4 className="m-0 mb-1 text-[10px] uppercase tracking-[0.07em] text-text-muted">Entities</h4>
            <ToggleList toggles={entityToggles.map((toggle) => ({ ...toggle, disabled: toggle.disabled || !enabled }))} />
          </section>
        )}
        {addressForm && (
          <section className="grid gap-1.5">
            <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">Addresses</h4>
            <Segmented
              items={[
                { id: 'base58', title: 'base58 (T…)', hint: 'Show Tron addresses in base58' },
                { id: 'hex', title: 'hex (0x…)', hint: 'Show Tron addresses in hex' },
              ]}
              value={addressForm.hex ? 'hex' : 'base58'}
              onChange={(id) => addressForm.onChange(id === 'hex')}
            />
          </section>
        )}
      </div>
    </PanelSection>
  );
}
