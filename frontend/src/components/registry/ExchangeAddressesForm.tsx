import { useMemo, useState, type FormEvent } from 'react';

import type { Me } from '../../api/account';
import {
  humanize,
  registryApi,
  scopeRequest,
  type AddressRole,
  type ExchangeRow,
  type ExchangeRowOutcome,
} from '../../api/registry';
import type { ChainInfo } from '../../api/types';
import { chunked } from '../../lib/bulk';
import { parseExchangeList } from '../../lib/exchangeList';
import { FormError, errorText } from '../Modal';
import { Button, Field, FieldLabel, Input, cx, focusRing } from '../ui';
import { ScopePicker, Select } from './common';

const MAX_ROWS = 1000;
const SHOWN = 200;
const EXCHANGE_ROLES: AddressRole[] = ['deposit', 'hot_wallet', 'cold_wallet', 'unknown'];

const OUTCOME_TITLE: Record<ExchangeRowOutcome, string> = {
  added: 'Added',
  already: 'Already there',
  conflict: 'Belongs to another entity',
  repeated: 'Repeated in the list',
  wrong_address: 'Not an address of this chain',
  failed: 'Not stored',
};

interface Done {
  exchange: string;
  entity: { id: string; name: string } | null;
  created: boolean;
  rows: ExchangeRow[];
}

export function ExchangeAddressesForm({ me, chains, initialChain, chainName, onOpen }: {
  me: Me;
  chains: ChainInfo[];
  initialChain: string;
  chainName: (id: number) => string;
  onOpen: (id: string) => void;
}) {
  const [scope, setScope] = useState('user');
  const [exchange, setExchange] = useState('');
  const [chain, setChain] = useState(initialChain);
  const [role, setRole] = useState<AddressRole | ''>('');
  const [source, setSource] = useState('');
  const [list, setList] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<Done[]>([]);

  const parsed = useMemo(
    () => parseExchangeList(list, { exchange, chain: Number(chain), role, source }, chains),
    [list, exchange, chain, role, source, chains],
  );
  const ready = parsed.total > 0 && parsed.problems.length === 0;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    setDone([]);
    try {
      const where = scopeRequest(scope);
      for (const group of parsed.groups) {
        for (const addresses of chunked(group.addresses, MAX_ROWS)) {
          const answer = await registryApi.addExchangeAddresses({ scope: where, exchange: group.exchange, addresses });
          setDone((current) => [...current, {
            exchange: group.exchange,
            entity: answer.entity,
            created: answer.created,
            rows: answer.rows,
          }]);
        }
      }
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="grid grid-cols-[minmax(0,1fr)] gap-3" onSubmit={(event) => void submit(event)}>
      <p className="m-0 text-xs text-text-secondary">
        Known addresses of an exchange become a registry entity: the graph names them, risk rules see an exchange and a trace stops there.
      </p>
      <div className="grid grid-cols-2 gap-2">
        <Field>
          <FieldLabel htmlFor="exchange-name">Exchange name</FieldLabel>
          <Input id="exchange-name" className="h-8 text-[13px]" maxLength={120} value={exchange} onChange={(event) => setExchange(event.target.value)} />
        </Field>
        <Field>
          <FieldLabel>Who sees it</FieldLabel>
          <ScopePicker me={me} value={scope} onChange={setScope} />
        </Field>
        <Field>
          <FieldLabel>Chain</FieldLabel>
          <Select aria-label="Chain" value={chain} onChange={(event) => setChain(event.target.value)}>
            {chains.map((item) => <option key={item.chain_id} value={String(item.chain_id)}>{item.name}</option>)}
          </Select>
        </Field>
        <Field>
          <FieldLabel>Role</FieldLabel>
          <Select aria-label="Role" value={role} onChange={(event) => setRole(event.target.value as AddressRole | '')}>
            <option value="">Choose a role</option>
            {EXCHANGE_ROLES.map((item) => <option key={item} value={item}>{humanize(item)}</option>)}
          </Select>
        </Field>
      </div>
      <Field>
        <FieldLabel htmlFor="exchange-source">Source: a link or how it is known</FieldLabel>
        <Input id="exchange-source" className="h-8 text-xs" maxLength={2000} value={source} onChange={(event) => setSource(event.target.value)} />
      </Field>
      <Field>
        <FieldLabel htmlFor="exchange-list">Addresses</FieldLabel>
        <textarea
          id="exchange-list"
          className={cx('min-h-32 rounded-ui-sm border border-hairline bg-plane px-2.5 py-1.5 font-mono-ui text-[11px] hover:border-hairline-strong focus:border-accent focus:outline-none', focusRing)}
          placeholder="One address per line, or CSV: address, chain, exchange, role, source"
          value={list}
          onChange={(event) => setList(event.target.value)}
        />
        <span className="text-[11px] text-text-muted">Empty CSV cells take the values above.</span>
      </Field>
      {parsed.problems.length > 0 && (
        <ul className="m-0 grid list-none gap-0.5 p-0 text-[11px] text-critical">
          {parsed.problems.slice(0, 5).map((problem, index) => (
            <li key={index}>
              <span>{`Line ${problem.line}`}</span>: <span>{problem.text}</span>
            </li>
          ))}
          {parsed.problems.length > 5 && <li>{`and ${parsed.problems.length - 5} more lines`}</li>}
        </ul>
      )}
      <FormError message={error} />
      <div>
        <Button type="submit" variant="primary" disabled={busy || !ready}>
          {busy ? 'Adding…' : parsed.total > 0 ? `Add addresses: ${parsed.total}` : 'Add addresses'}
        </Button>
      </div>
      {done.map((item, index) => <Result key={index} done={item} chainName={chainName} onOpen={onOpen} />)}
    </form>
  );
}

function Result({ done, chainName, onOpen }: {
  done: Done;
  chainName: (id: number) => string;
  onOpen: (id: string) => void;
}) {
  const { entity } = done;
  const counts = (Object.keys(OUTCOME_TITLE) as ExchangeRowOutcome[])
    .map((outcome) => ({ outcome, count: done.rows.filter((row) => row.outcome === outcome).length }))
    .filter((item) => item.count > 0);
  const rows = [...done.rows].sort((left, right) => Number(left.outcome === 'added') - Number(right.outcome === 'added'));
  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2.5 text-xs">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium" data-no-i18n>{entity?.name ?? done.exchange}</span>
        {done.created && <span className="text-text-muted">New entity</span>}
        {entity && <Button className="h-6 px-1.5 text-[11px]" onClick={() => onOpen(entity.id)}>Open the entity</Button>}
      </div>
      <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-[11px] text-text-secondary tabular-nums">
        {counts.map(({ outcome, count }) => (
          <span key={outcome}><span>{OUTCOME_TITLE[outcome]}</span>: {count}</span>
        ))}
      </div>
      <ul className="m-0 grid max-h-64 list-none grid-cols-[minmax(0,1fr)] gap-1 overflow-y-auto p-0 text-[11px]">
        {rows.slice(0, SHOWN).map((row, index) => (
          <li key={index} className="grid grid-cols-[minmax(0,1fr)] gap-px">
            <span className="truncate font-mono-ui" data-no-i18n title={row.address}>{row.address}</span>
            <span className={row.outcome === 'added' || row.outcome === 'already' ? 'text-text-muted' : 'text-critical'}>
              <span data-no-i18n>{chainName(row.chain_id)}</span>
              {' · '}
              <span>{humanize(row.role)}</span>
              {' · '}
              <span>{OUTCOME_TITLE[row.outcome]}</span>
              {row.message && row.outcome !== 'wrong_address' && <>{' · '}<span>{row.message}</span></>}
            </span>
          </li>
        ))}
      </ul>
      {rows.length > SHOWN && <span className="text-[11px] text-text-muted">{`and ${rows.length - SHOWN} more rows`}</span>}
    </section>
  );
}
