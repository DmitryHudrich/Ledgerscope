import { useState } from 'react';

import type { TraceDirection, TraceSettings } from '../api/types';
import { displayAddress, parseAddressList } from '../lib/chain';
import { shortAddress } from '../lib/format';
import { DIRECTION_TITLE } from '../lib/traceSettings';
import { Modal } from './Modal';
import { Button, Field, FieldLabel, Input, cx } from './ui';

interface Props {
  seeds: string[];
  initial: TraceSettings;
  maxDepth: number;
  busy: boolean;
  onTrace: (settings: TraceSettings) => void;
  onClose: () => void;
}

const DIRECTIONS: Array<{ value: TraceDirection; hint: string }> = [
  { value: 'forward', hint: 'Haircut: every outgoing transfer carries the tainted share of the balance it was paid from.' },
  { value: 'backward', hint: 'Walks the incoming transfers back and splits what the address received between the sources, pro rata.' },
  { value: 'both', hint: 'Runs both and draws them as one layer.' },
];

export function TraceDialog({ seeds, initial, maxDepth, busy, onTrace, onClose }: Props) {
  const [direction, setDirection] = useState<TraceDirection>(initial.direction);
  const [hops, setHops] = useState(String(Math.min(initial.hops, maxDepth)));
  const [share, setShare] = useState(String(initial.minSharePercent));
  const [origins, setOrigins] = useState(String(initial.maxOrigins));
  const [stops, setStops] = useState(initial.stops.map(displayAddress).join('\n'));

  const parsedHops = Number(hops);
  const parsedShare = Number(share);
  const parsedOrigins = Number(origins);
  const stopList = parseAddressList(stops);
  const hopsBad = !Number.isInteger(parsedHops) || parsedHops < 1 || parsedHops > maxDepth;
  const shareBad = !Number.isFinite(parsedShare) || parsedShare < 0 || parsedShare > 100;
  const originsBad = !Number.isInteger(parsedOrigins) || parsedOrigins < 1 || parsedOrigins > 256;
  const backward = direction !== 'forward';
  const invalid = hopsBad || shareBad || (backward && originsBad) || stopList.invalid.length > 0;

  const submit = () => {
    if (invalid || busy) return;
    onTrace({
      direction,
      hops: parsedHops,
      minSharePercent: parsedShare,
      maxOrigins: originsBad ? initial.maxOrigins : parsedOrigins,
      stops: stopList.addresses,
    });
  };

  return (
    <Modal
      title="Trace funds"
      subtitle={seeds.length === 1
        ? <span className="font-mono-ui">{shortAddress(displayAddress(seeds[0]), 10, 8)}</span>
        : `${seeds.length} selected addresses`}
      onClose={onClose}
      footer={(
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={invalid || busy} onClick={submit}>
            {busy ? 'Tracing…' : 'Trace'}
          </Button>
        </>
      )}
    >
      <form
        className="grid gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <div className="grid gap-1.5" role="radiogroup" aria-label="Direction">
          <span className="text-[10px] uppercase tracking-[0.07em] text-text-muted">Direction</span>
          {DIRECTIONS.map((option) => (
            <button
              key={option.value}
              type="button"
              role="radio"
              aria-checked={direction === option.value}
              className={cx(
                'grid cursor-pointer gap-0.5 rounded-ui-sm border border-hairline bg-transparent px-3 py-2 text-left',
                direction === option.value && 'border-[color-mix(in_srgb,var(--accent)_55%,transparent)] bg-[color-mix(in_srgb,var(--accent)_10%,transparent)]',
              )}
              onClick={() => setDirection(option.value)}
            >
              <span className="text-[13px] font-medium">{DIRECTION_TITLE[option.value]}</span>
              <span className="text-[11px] text-text-muted">{option.hint}</span>
            </button>
          ))}
        </div>

        <div className="grid grid-cols-3 gap-3">
          <Field>
            <FieldLabel htmlFor="trace-hops">Hops</FieldLabel>
            <Input id="trace-hops" type="number" min={1} max={maxDepth} step={1} invalid={hopsBad} value={hops} onChange={(event) => setHops(event.target.value)} />
          </Field>
          <Field>
            <FieldLabel htmlFor="trace-share">Min share, %</FieldLabel>
            <Input id="trace-share" type="number" min={0} max={100} step={0.1} invalid={shareBad} value={share} onChange={(event) => setShare(event.target.value)} />
          </Field>
          <Field>
            <FieldLabel htmlFor="trace-origins">Max sources</FieldLabel>
            <Input id="trace-origins" type="number" min={1} max={256} step={1} disabled={!backward} invalid={backward && originsBad} value={origins} onChange={(event) => setOrigins(event.target.value)} />
          </Field>
        </div>

        <Field>
          <FieldLabel htmlFor="trace-stops">Stop at these addresses</FieldLabel>
          <textarea
            id="trace-stops"
            rows={3}
            spellCheck={false}
            className={cx(
              'min-h-[60px] resize-y rounded-ui-sm border border-hairline bg-plane px-2 py-1 font-mono-ui text-xs text-inherit focus:border-accent focus:outline-none',
              stopList.invalid.length > 0 && 'border-critical',
            )}
            placeholder="One per line. Labeled addresses (exchanges, bridges) stop the trace anyway."
            value={stops}
            onChange={(event) => setStops(event.target.value)}
          />
          {stopList.invalid.length > 0 && (
            <span className="text-[11px] text-critical">Not an address: {stopList.invalid[0]}</span>
          )}
        </Field>
        <p className="m-0 text-[11px] text-text-muted">
          The trace is drawn as a layer over the current graph and uses the same block range. Clear it from the layer bar on the canvas.
        </p>
      </form>
    </Modal>
  );
}
