import type { ReactNode } from 'react';

import { Checkbox, PanelSection, cx, focusRing } from './ui';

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

export interface Toggle {
  id: string;
  label: string;
  hint: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}

interface Props {
  display?: { modes: DisplayModeOption[]; mode: string; onChange: (id: string) => void };
  labels: LabelModeOption[];
  labelMode: string;
  onLabelModeChange: (id: string) => void;
  toggles: Toggle[];
  ownToggles?: Toggle[];
  ownSlot?: ReactNode;
  trailSlot?: ReactNode;
  panelToggles: Toggle[];
  sharedToggles: Toggle[];
  fiatSlot?: ReactNode;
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

function Heading({ children }: { children: ReactNode }) {
  return <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">{children}</h4>;
}

export function ViewPanel({ display, labels, labelMode, onLabelModeChange, toggles, ownToggles, ownSlot, trailSlot, panelToggles, sharedToggles, fiatSlot, addressForm }: Props) {
  return (
    <div className="h-full overflow-y-auto overscroll-contain">
      <PanelSection className="grid gap-4 border-b-0 px-3 py-4">
        {display && (
          <section className="grid gap-1.5">
            <Heading>Display</Heading>
            <div className="grid gap-1">
            {display.modes.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-pressed={display.mode === item.id}
                className={cx(
                  'flex cursor-pointer items-center gap-2 rounded-ui-sm border px-2 py-1.5 text-left disabled:cursor-default disabled:opacity-45',
                  focusRing,
                  display.mode === item.id ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_10%,transparent)]' : 'border-hairline hover:border-hairline-strong hover:bg-surface-2',
                )}
                onClick={() => display.onChange(item.id)}
              >
                <span className={cx('flex size-4 flex-none items-center justify-center', display.mode === item.id ? 'text-accent' : 'text-text-muted')}>{item.icon}</span>
                <span className="grid min-w-0">
                  <span className={cx('text-xs', display.mode === item.id ? 'font-medium text-accent' : 'text-text-primary')}>{item.title}</span>
                  <span className="text-[11px] leading-snug text-text-muted">{item.hint}</span>
                </span>
              </button>
            ))}
            </div>
          </section>
        )}
        {ownToggles && ownToggles.length > 0 && (
          <section className="grid gap-1.5">
            <Heading>Addresses and neighbours</Heading>
            <ToggleList toggles={ownToggles} />
          </section>
        )}
        {ownSlot}
        {trailSlot}
        <section className="grid gap-1.5">
          <Heading>Labels</Heading>
          <Segmented items={labels} value={labelMode} onChange={onLabelModeChange} />
          <ToggleList toggles={toggles} />
        </section>
        <section className="grid gap-1.5 border-t border-hairline pt-3">
          <Heading>All views</Heading>
          <ToggleList toggles={sharedToggles} />
          {addressForm && (
            <>
              <Heading>Addresses</Heading>
              <Segmented
                items={[
                  { id: 'base58', title: 'base58 (T…)', hint: 'Show Tron addresses in base58' },
                  { id: 'hex', title: 'hex (0x…)', hint: 'Show Tron addresses in hex' },
                ]}
                value={addressForm.hex ? 'hex' : 'base58'}
                onChange={(id) => addressForm.onChange(id === 'hex')}
              />
            </>
          )}
        </section>
        {fiatSlot && (
          <section className="grid gap-1.5 border-t border-hairline pt-3">
            <Heading>Amounts in money</Heading>
            {fiatSlot}
          </section>
        )}
        <section className="grid gap-1.5 border-t border-hairline pt-3">
          <Heading>Panels</Heading>
          <ToggleList toggles={panelToggles} />
        </section>
      </PanelSection>
    </div>
  );
}
