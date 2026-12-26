import type { GraphEdge } from '../api/types';
import { retryValues, setFiatSettings, sumHint, sumText, sumValues, useFiat, validRate } from '../lib/fiat';
import { Select } from './registry/common';
import { Button, Input, cx } from './ui';
import { useState } from 'react';

export function Fiat({ edges, asset, className }: { edges: Iterable<GraphEdge>; asset?: string; className?: string }) {
  const { book, settings } = useFiat();
  if (!book) return null;
  const sum = sumValues(book, edges, asset);
  const text = sumText(sum, settings.currency);
  if (text === null) return null;
  return (
    <span data-no-i18n className={cx('text-[10px] tabular-nums text-text-muted', className)} title={sumHint(sum, settings)}>
      {text}
    </span>
  );
}

export function FiatTotal({ label, edges }: { label: string; edges: GraphEdge[] }) {
  const { book, settings } = useFiat();
  if (!book) return null;
  const sum = sumValues(book, edges);
  const text = sumText(sum, settings.currency);
  if (text === null) return null;
  const failed = [...sum.missing.values()].some((item) => item.gap === 'unavailable');
  return (
    <div className="mt-2 flex items-baseline justify-between gap-2 text-xs">
      <span className="text-text-muted">{label}</span>
      <span className="flex items-baseline gap-1">
        <span data-no-i18n className="text-right tabular-nums" title={sumHint(sum, settings)}>{text}</span>
        {failed && <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => retryValues(book, edges)}>Retry</Button>}
      </span>
    </div>
  );
}

export function CurrencySelect({ value, onChange, off = true, disabled }: { value: string; onChange: (code: string) => void; off?: boolean; disabled?: boolean }) {
  const { offered } = useFiat();
  return (
    <Select value={value} disabled={disabled || !offered?.enabled} aria-label="Currency" onChange={(event) => onChange(event.target.value)}>
      {off && <option value="">Off, tokens only</option>}
      {(offered?.currencies ?? []).map((currency) => <option key={currency.code} value={currency.code}>{currency.code}</option>)}
    </Select>
  );
}

export function FiatControls({ onCurrency }: { onCurrency: (code: string) => void }) {
  const { settings, offered } = useFiat();
  const [draft, setDraft] = useState(settings.customRate);
  const [owner, setOwner] = useState(settings.currency);
  if (owner !== settings.currency) {
    setOwner(settings.currency);
    setDraft(settings.customRate);
  }
  if (!offered) return null;
  if (!offered.enabled) return <p className="m-0 text-[11px] text-text-muted">Prices are switched off on this server.</p>;
  const invalid = draft !== '' && !validRate(draft);
  return (
    <div className="grid gap-1.5">
      <CurrencySelect value={settings.currency} onChange={onCurrency} />
      {settings.currency !== '' && (
        <Select value={settings.basis} aria-label="Price moment" onChange={(event) => setFiatSettings({ basis: event.target.value === 'now' ? 'now' : 'transaction' })}>
          <option value="transaction">Price at the time of the transaction</option>
          <option value="now">Today&apos;s price</option>
        </Select>
      )}
      {settings.currency !== '' && settings.currency !== 'USD' && (
        <label className="grid gap-1 text-[11px] text-text-muted">
          Your own rate per 1 USD, empty for the official one
          <Input
            className="h-7 text-xs"
            inputMode="decimal"
            aria-invalid={invalid}
            value={draft}
            onChange={(event) => {
              const next = event.target.value.trim().replace(',', '.');
              setDraft(next);
              if (next === '' || validRate(next)) setFiatSettings({ customRate: next });
            }}
          />
          {invalid && <span className="text-critical">A positive number is needed, such as 95.5</span>}
        </label>
      )}
      <p className="m-0 text-[11px] leading-snug text-text-muted">An estimate for reading only. Traces and taint always follow token amounts.</p>
    </div>
  );
}
