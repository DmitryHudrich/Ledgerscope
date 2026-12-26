import { useMemo, useState } from 'react';

import { edgeEndpoints } from '../api/edges';
import type { GraphResponse } from '../api/types';
import { displayAddress, parseAddressInput } from '../lib/chain';
import { shortAddress } from '../lib/format';
import { isSwapNode } from '../lib/swapNodes';
import { MAX_STOPS, type HopKind, type Trail } from '../lib/trail';
import { Button, Checkbox, Input, cx, focusRing } from './ui';

const MIN_QUERY = 2;
const MAX_HITS = 8;

const HOP_TITLE: Record<HopKind, string> = {
  forward: 'Money went this way',
  against: 'Part of the way goes against the money',
  linked: 'Linked only by calls, no transfers',
  none: 'No path on the loaded graph',
};

interface Props {
  response: GraphResponse | null;
  stops: string[];
  trail: Trail | null;
  shown: boolean;
  dimRest: boolean;
  selected: string[];
  onStops: (stops: string[]) => void;
  onShown: (on: boolean) => void;
  onDimRest: (on: boolean) => void;
  onCenter: (id: string) => void;
}

export function TrailPanel({ response, stops, trail, shown, dimRest, selected, onStops, onShown, onDimRest, onCenter }: Props) {
  const [query, setQuery] = useState('');
  const names = useMemo(() => {
    const map = new Map<string, string>();
    for (const node of response?.nodes ?? []) {
      map.set(node.address.toLowerCase(), node.labels.find((label) => !label.warning && label.value.trim() !== '')?.value.trim() ?? '');
    }
    for (const edge of response?.edges ?? []) {
      const ends = edgeEndpoints(edge);
      for (const id of ends ? [ends.from.toLowerCase(), ends.to.toLowerCase()] : []) if (!map.has(id)) map.set(id, '');
    }
    return map;
  }, [response]);
  const typed = parseAddressInput(query);
  const hits = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (needle.length < MIN_QUERY || typed) return [];
    const out: string[] = [];
    for (const [id, name] of names) {
      if (isSwapNode(id) || !(name.toLowerCase().includes(needle) || id.includes(needle) || displayAddress(id).toLowerCase().includes(needle))) continue;
      out.push(id);
      if (out.length === MAX_HITS) break;
    }
    return out;
  }, [names, query, typed]);
  const fresh = selected.filter((id) => !stops.includes(id));
  const nameOf = (id: string) => names.get(id) || shortAddress(id, 8, 6);

  const add = (ids: string[]) => {
    const next = [...stops];
    for (const id of ids) if (next[next.length - 1] !== id) next.push(id);
    onStops(next.slice(0, MAX_STOPS));
    setQuery('');
  };
  const drop = (at: number) => onStops(stops.filter((_, index) => index !== at).filter((id, index, list) => id !== list[index - 1]));
  const move = (at: number, by: number) => {
    const next = [...stops];
    [next[at], next[at + by]] = [next[at + by], next[at]];
    onStops(next.filter((id, index, list) => id !== list[index - 1]));
  };

  return (
    <section className="grid gap-1.5">
      <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">Path through addresses</h4>
      <p className="m-0 text-[11px] leading-snug text-text-muted">The shortest way through every address of the list, in order. They stay on the canvas even when hidden or filtered out.</p>
      <form
        className="flex gap-1"
        onSubmit={(event) => {
          event.preventDefault();
          if (typed) add([typed]);
          else if (hits.length > 0) add([hits[0]]);
        }}
      >
        <Input className="flex-1" value={query} placeholder="Address or label" aria-label="Add an address to the path" onChange={(event) => setQuery(event.target.value)} />
        <Button type="submit" className="h-6 px-2" disabled={(!typed && hits.length === 0) || stops.length >= MAX_STOPS}>Add</Button>
      </form>
      {hits.length > 0 && (
        <ul className="m-0 list-none rounded-ui-sm border border-hairline p-0 text-xs">
          {hits.map((id) => (
            <li key={id}>
              <button type="button" className={cx('flex w-full cursor-pointer items-baseline gap-2 border-0 bg-transparent px-2 py-1 text-left hover:bg-surface-2', focusRing)} onClick={() => add([id])}>
                <span className="min-w-0 truncate" data-no-i18n>{nameOf(id)}</span>
                {names.get(id) && <span className="ml-auto flex-none font-mono-ui text-[11px] text-text-muted" data-no-i18n>{shortAddress(id, 6, 4)}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
      {fresh.length > 0 && (
        <Button className="h-6 px-2" disabled={stops.length >= MAX_STOPS} title="Added in the order they were selected" onClick={() => add(fresh)}>
          <span>Add selected</span> <span className="tabular-nums" data-no-i18n>{fresh.length}</span>
        </Button>
      )}
      {stops.length > 0 && (
        <ol className="m-0 max-h-80 list-none overflow-y-auto overscroll-contain rounded-ui-sm border border-hairline p-0 text-xs">
          {stops.map((id, index) => {
            const hop = index > 0 ? trail?.hops[index - 1] : undefined;
            const between = hop?.path?.slice(1, -1) ?? [];
            return (
              <li key={`${index}:${id}`} className="border-b border-hairline px-2 py-1 last:border-b-0">
                {hop && (
                  <div className={cx('mb-1 text-[11px] leading-snug', hop.kind === 'none' ? 'text-critical' : 'text-text-muted')}>
                    <span>{HOP_TITLE[hop.kind]}</span>
                    {between.length > 0 && (
                      <span className="flex flex-wrap gap-x-1.5">
                        {between.map((step) => (
                          <button key={step} type="button" className={cx('max-w-full cursor-pointer truncate border-0 bg-transparent p-0 text-[11px] text-text-secondary hover:underline', focusRing)} data-no-i18n title={displayAddress(step)} onClick={() => onCenter(step)}>
                            → {nameOf(step)}
                          </button>
                        ))}
                      </span>
                    )}
                  </div>
                )}
                <div className="flex items-center gap-1">
                  <span className="w-4 flex-none tabular-nums text-text-muted" data-no-i18n>{index + 1}</span>
                  <button type="button" className={cx('min-w-0 flex-1 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-accent hover:underline', focusRing)} data-no-i18n title={displayAddress(id)} onClick={() => onCenter(id)}>
                    {nameOf(id)}
                  </button>
                  <Button variant="ghost" className="h-6 px-1.5" title="Move up" aria-label="Move up" disabled={index === 0} onClick={() => move(index, -1)}>↑</Button>
                  <Button variant="ghost" className="h-6 px-1.5" title="Move down" aria-label="Move down" disabled={index === stops.length - 1} onClick={() => move(index, 1)}>↓</Button>
                  <Button variant="ghost" className="h-6 px-1.5" title="Remove" aria-label="Remove" onClick={() => drop(index)}>×</Button>
                </div>
              </li>
            );
          })}
        </ol>
      )}
      {stops.length > 0 && (
        <div className="grid">
          <Checkbox checked={shown} onChange={(event) => onShown(event.target.checked)}>Show the path</Checkbox>
          <Checkbox checked={dimRest} disabled={!shown} onChange={(event) => onDimRest(event.target.checked)}>Dim everything else</Checkbox>
          <Button className="mt-1 h-6 px-2" onClick={() => onStops([])}>Clear the path</Button>
        </div>
      )}
    </section>
  );
}
