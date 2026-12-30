import { useEffect, useState } from 'react';

import { riskApi } from '../api/risk';
import type { RuleSet, TaintMethod, TraceDirection, TraceSettings } from '../api/types';
import { displayAddress, parseAddressList } from '../lib/chain';
import { DIRECTION_TITLE, MAX_REACH_DAYS } from '../lib/traceSettings';
import { Modal } from './Modal';
import { Button, Checkbox, Field, FieldLabel, Input, cx } from './ui';
import { Select } from './registry/common';
import { addressName } from '../lib/labelDisplay';

interface Props {
  seeds: string[];
  initial: TraceSettings;
  maxDepth: number;
  busy: boolean;
  signedIn: boolean;
  onTrace: (settings: TraceSettings) => void;
  onClose: () => void;
}

const DIRECTIONS: Array<{ value: TraceDirection; hint: string }> = [
  { value: 'forward', hint: 'Follows the outgoing transfers to exchanges, bridges and other services.' },
  { value: 'backward', hint: 'Walks the incoming transfers back and splits what the address received between the sources.' },
  { value: 'both', hint: 'Runs both and draws them as one layer.' },
];

const METHOD_HINT: Array<{ value: TaintMethod; title: string; hint: string }> = [
  { value: 'haircut', title: 'Pro rata (haircut)', hint: 'Every payment carries the same share as the balance it was paid from.' },
  { value: 'fifo', title: 'First in, first out (FIFO)', hint: 'What came first leaves first.' },
  { value: 'poison', title: 'Everything touched (poison)', hint: 'One traced coin marks the whole balance. An upper limit, not an estimate.' },
];

export function TraceDialog({ seeds, initial, maxDepth, busy, signedIn, onTrace, onClose }: Props) {
  const [direction, setDirection] = useState<TraceDirection>(initial.direction);
  const [hops, setHops] = useState(String(Math.min(initial.hops, maxDepth)));
  const [share, setShare] = useState(String(initial.minSharePercent));
  const [origins, setOrigins] = useState(String(initial.maxOrigins));
  const [stops, setStops] = useState(initial.stops.map(displayAddress).join('\n'));

  const [method, setMethod] = useState<TaintMethod>(initial.method);
  const [compare, setCompare] = useState(initial.compare);
  const [ruleSet, setRuleSet] = useState(initial.ruleSet);
  const [followBridges, setFollowBridges] = useState(initial.followBridges);
  const [bridgeDataset, setBridgeDataset] = useState(false);
  const [reach, setReach] = useState(String(initial.reachDays));
  const [ruleSets, setRuleSets] = useState<RuleSet[]>([]);

  useEffect(() => {
    if (!signedIn) {
      setRuleSet(null);
      return;
    }
    let alive = true;
    riskApi.ruleSets().then((found) => {
      if (!alive) return;
      setRuleSets(found);
      setRuleSet((current) => (found.some((set) => set.id === current) ? current : null));
    }).catch(() => alive && setRuleSet(null));
    return () => {
      alive = false;
    };
  }, [signedIn]);

  const parsedHops = Number(hops);
  const parsedShare = Number(share);
  const parsedOrigins = Number(origins);
  const stopList = parseAddressList(stops);
  const hopsBad = !Number.isInteger(parsedHops) || parsedHops < 1 || parsedHops > maxDepth;
  const shareBad = !Number.isFinite(parsedShare) || parsedShare < 0 || parsedShare > 100;
  const originsBad = !Number.isInteger(parsedOrigins) || parsedOrigins < 1 || parsedOrigins > 256;
  const backward = direction !== 'forward';
  const parsedReach = Number(reach);
  const reachBad = !Number.isInteger(parsedReach) || parsedReach < 1 || parsedReach > MAX_REACH_DAYS;
  const invalid = (followBridges && reachBad) || hopsBad || shareBad || (backward && originsBad) || stopList.invalid.length > 0;

  const submit = () => {
    if (invalid || busy) return;
    onTrace({
      direction,
      hops: parsedHops,
      minSharePercent: parsedShare,
      maxOrigins: originsBad ? initial.maxOrigins : parsedOrigins,
      stops: stopList.addresses,
      method,
      compare,
      ruleSet,
      followBridges,
      bridgeDataset: followBridges && bridgeDataset,
      reachDays: reachBad ? initial.reachDays : parsedReach,
    });
  };

  return (
    <Modal
      title="Trace funds"
      subtitle={seeds.length === 1
        ? <span className="font-mono-ui">{addressName(seeds[0], 10, 8)}</span>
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
          <FieldLabel htmlFor="trace-method">How shares are counted</FieldLabel>
          <Select id="trace-method" value={method} onChange={(event) => setMethod(event.target.value as TaintMethod)}>
            {METHOD_HINT.map((option) => <option key={option.value} value={option.value}>{option.title}</option>)}
          </Select>
          <span className="text-[11px] text-text-muted">{METHOD_HINT.find((option) => option.value === method)?.hint}</span>
          <Checkbox checked={compare} onChange={(event) => setCompare(event.target.checked)}>Also count by the other two and compare</Checkbox>
        </Field>
        <div className="grid gap-1.5">
          <Checkbox checked={followBridges} onChange={(event) => setFollowBridges(event.target.checked)}>Follow the money through bridges between Ethereum and Tron</Checkbox>
          <span className="text-[11px] text-text-muted">Both sides are joined only by the order number of the bridge. If the money went to another network, the trace shows which one and stops there.</span>
          {followBridges && (
            <>
              <Field>
                <FieldLabel htmlFor="trace-reach">Days to follow on the other network</FieldLabel>
                <Input id="trace-reach" type="number" min={1} max={MAX_REACH_DAYS} step={1} invalid={reachBad} value={reach} onChange={(event) => setReach(event.target.value)} />
              </Field>
              <Checkbox checked={bridgeDataset} onChange={(event) => setBridgeDataset(event.target.checked)}>If the nodes have nothing, look in the AWS daily files of Ethereum</Checkbox>
              {bridgeDataset && <span className="text-[11px] text-critical">Downloads about 2 GB for each day searched. The files appear about a day later, and there are none for Tron.</span>}
            </>
          )}
        </div>
        {ruleSets.length > 1 && (
          <Field>
            <FieldLabel htmlFor="trace-rules">Risk rules</FieldLabel>
            <Select id="trace-rules" value={ruleSet ?? ''} onChange={(event) => setRuleSet(event.target.value || null)}>
              {ruleSets.map((set) => <option key={set.id ?? ''} value={set.id ?? ''} data-no-i18n>{set.name} v{set.version}</option>)}
            </Select>
          </Field>
        )}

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
            placeholder="One per line. Exchanges, mixers, bridges and other services stop the trace anyway; labeled personal wallets do not."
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
