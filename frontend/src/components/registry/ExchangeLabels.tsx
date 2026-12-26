import { useMemo, useState, type Dispatch, type SetStateAction } from 'react';

import { sourceKindName } from '../../api/account';
import type { ChainInfo } from '../../api/types';
import type { Current, ExchangeFile } from '../../lib/registryExchange';
import { labelChoice, labelStates, type Choices, type LabelChoice, type LabelState } from '../../lib/registryImport';
import { Button } from '../ui';
import { Select } from './common';

type Show = 'all' | LabelState['state'];

const SHOW_TITLE: Record<Show, string> = { all: 'All', new: 'New', conflict: 'With conflicts', same: 'Already there' };
const PAGE = 200;

export function LabelsStep({ file, current, choices, chains, onChange }: {
  file: ExchangeFile;
  current: Current;
  choices: Choices;
  chains: ChainInfo[];
  onChange: Dispatch<SetStateAction<Choices | null>>;
}) {
  const [show, setShow] = useState<Show>('all');
  const [limit, setLimit] = useState(PAGE);
  const names = useMemo(() => new Map(chains.map((chain) => [chain.chain_id, chain.name] as const)), [chains]);
  const states = useMemo(() => labelStates(file, current, choices.scope), [choices.scope, current, file]);
  const indexes = file.labels.map((_, index) => index);
  const count = (item: Show) => indexes.filter((index) => item === 'all' || states[index].state === item).length;
  const shown = indexes.filter((index) => show === 'all' || states[index].state === show);

  const all = (pick: (state: LabelState) => LabelChoice) => onChange((held) => held && {
    ...held,
    labels: { ...held.labels, ...Object.fromEntries(shown.filter((index) => states[index].state !== 'same').map((index) => [index, pick(states[index])])) },
  });

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3 text-xs">
      <div className="flex flex-wrap items-center gap-1">
        {(Object.keys(SHOW_TITLE) as Show[]).map((item) => (
          <Button key={item} aria-pressed={show === item} onClick={() => { setShow(item); setLimit(PAGE); }}>
            <span>{SHOW_TITLE[item]}</span> <span className="tabular-nums">{count(item)}</span>
          </Button>
        ))}
        <span className="ml-auto flex flex-wrap items-center gap-1">
          <span className="text-text-muted">For the listed</span>
          <Button onClick={() => all((state) => (state.state === 'conflict' ? 'skip' : 'add'))}>Keep mine</Button>
          <Button onClick={() => all((state) => (state.state === 'conflict' ? 'replace' : 'add'))}>Take from the file</Button>
          <Button onClick={() => all(() => 'add')}>Keep both</Button>
          <Button onClick={() => all(() => 'skip')}>Skip</Button>
        </span>
      </div>
      <div className="grid max-h-[420px] content-start gap-1 overflow-y-auto">
        {shown.slice(0, limit).map((index) => {
          const label = file.labels[index];
          const state = states[index];
          return (
            <div key={index} className="flex flex-wrap items-center gap-2 rounded-ui-sm border border-hairline px-2 py-1.5">
              <span className="min-w-0 flex-1">
                <strong className="break-words" data-no-i18n>{label.value}</strong>
                <span className="ml-2 text-text-muted">{sourceKindName(label.source.kind)}</span>
                <span className="block break-all font-mono-ui text-[11px] text-text-muted" data-no-i18n>{label.address} · {names.get(label.chain) ?? label.chain}</span>
                {state.state === 'conflict' && state.mine && <span className="block text-critical"><span>Mine</span>: <span data-no-i18n>{state.mine.value}</span></span>}
              </span>
              {state.state === 'same' ? <span className="text-text-muted">already there</span> : (
                <Select
                  aria-label={`Action for ${label.value}`}
                  value={labelChoice(choices, index, state)}
                  onChange={(event) => onChange((held) => held && { ...held, labels: { ...held.labels, [index]: event.target.value as LabelChoice } })}
                >
                  <option value="skip">{state.state === 'conflict' ? 'Keep mine' : 'Skip'}</option>
                  {state.state === 'conflict' && <option value="replace">Take from the file</option>}
                  <option value="add">{state.state === 'conflict' ? 'Keep both' : 'Add'}</option>
                </Select>
              )}
            </div>
          );
        })}
        {shown.length === 0 && <span className="py-2 text-text-muted">Nothing here</span>}
        {shown.length > limit && <Button className="justify-self-start" onClick={() => setLimit(limit + PAGE)}>Show more</Button>}
      </div>
    </div>
  );
}
