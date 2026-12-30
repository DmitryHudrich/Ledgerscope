import { useState, type ClipboardEvent, type FormEvent } from 'react';

import type { ChainInfo, GraphRoot } from '../api/types';
import { addressesOn } from '../lib/networks';
import { Button, Input, cx } from './ui';

interface Props {
  chain: ChainInfo | null;
  chains: ChainInfo[];
  roots: GraphRoot[];
  maxRoots: number;
  onSubmit: (addresses: string[]) => void;
  loading: boolean;
}

export function AddressForm({ chain, chains, roots, maxRoots, onSubmit, loading }: Props) {
  const [draft, setDraft] = useState('');

  const [network, setNetwork] = useState<number | null>(null);
  const home = chain?.chain_id ?? null;
  const picked = chains.some((item) => item.chain_id === network) ? network : home;
  const { addresses: typed, invalid: rejected } = addressesOn(draft, chains, home, picked);
  const invalid = rejected.length > 0;
  const fresh = typed.filter((address) => !roots.some((root) => root.address === address));
  const room = Math.max(0, maxRoots - roots.length);
  const full = fresh.length > room;
  const canAdd = fresh.length > 0 && !full;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (loading || !canAdd || invalid) return;
    onSubmit(typed);
    setDraft('');
  };

  const paste = (event: ClipboardEvent<HTMLInputElement>) => {
    const text = event.clipboardData.getData('text');
    if (!/[\r\n]/.test(text)) return;
    event.preventDefault();
    const input = event.currentTarget;
    const start = input.selectionStart ?? draft.length;
    const end = input.selectionEnd ?? draft.length;
    const joined = text.trim().replace(/\s+/g, ' ');
    setDraft(`${draft.slice(0, start)}${joined}${draft.slice(end)}`);
  };

  const hint = invalid
    ? `Not an address: ${rejected[0]}${rejected.length > 1 ? ` and ${rejected.length - 1} more` : ''}`
    : full
      ? `Only ${room} more root${room === 1 ? '' : 's'} fit (limit ${maxRoots})`
      : typed.length > 0 && fresh.length === 0
        ? 'Already on the canvas as a root'
        : fresh.length > 1
          ? `${fresh.length} new addresses`
          : null;

  return (
    <form className="grid gap-1.5 border-b border-hairline p-2.5" onSubmit={submit}>
      {chains.length > 1 && (
        <select
          className="h-6 min-w-0 rounded-ui-sm border border-hairline bg-plane px-1.5 text-xs text-inherit"
          aria-label="Network of the address"
          value={picked ?? ''}
          onChange={(event) => setNetwork(Number(event.target.value))}
        >
          {chains.map((item) => <option key={item.chain_id} value={item.chain_id}>{item.name}</option>)}
        </select>
      )}
      <label className="sr-only" htmlFor="q-wallet">Wallet or address</label>
      <Input
        id="q-wallet"
        className="w-full font-mono-ui"
        invalid={invalid || full}
        title={hint ?? undefined}
        value={draft}
        spellCheck={false}
        autoComplete="off"
        placeholder={`Paste ${chains.find((item) => item.chain_id === picked)?.name ?? 'Ethereum'} ${chains.find((item) => item.chain_id === picked)?.family === 'tron' ? 'T… or 0x… address' : '0x… address'}`}
        onChange={(event) => setDraft(event.target.value)}
        onPaste={paste}
      />
      {hint && (
        <span className={cx('text-[11px]', invalid || full ? 'text-critical' : 'text-text-muted')} role="status">{hint}</span>
      )}
      <Button
        variant="primary"
        type="submit"
        disabled={!canAdd || invalid || loading}
      >
        {loading ? 'Adding…' : 'Add'}
      </Button>
    </form>
  );
}
