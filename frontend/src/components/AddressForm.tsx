import { useState, type ClipboardEvent, type FormEvent } from 'react';

import type { ChainInfo, GraphRoot, GraphScope } from '../api/types';
import { addressHint, displayAddress, parseAddressList } from '../lib/chain';
import { Button, Input, cx } from './ui';

interface Props {
  chain: ChainInfo | null;
  roots: GraphRoot[];
  maxRoots: number;
  scope: GraphScope;
  onScopeChange: (next: GraphScope) => void;
  onSubmit: (addresses: string[]) => void;
  loading: boolean;
}

const SCOPES: Array<{ value: GraphScope; label: string; title: string }> = [
  { value: 'roots', label: 'Addresses', title: 'Walk out from the addresses you add' },
  { value: 'taint', label: 'Taint', title: 'Follow tainted funds out of the addresses you add, in time order' },
  { value: 'blocks', label: 'All txs', title: 'Every transaction inside the block range' },
];

export function AddressForm({ chain, roots, maxRoots, scope, onScopeChange, onSubmit, loading }: Props) {
  const [draft, setDraft] = useState(roots[0] ? displayAddress(roots[0].address) : '');

  const { addresses: typed, invalid: rejected } = parseAddressList(draft);
  const invalid = rejected.length > 0;
  const fresh = typed.filter((address) => !roots.some((root) => root.address === address));
  const room = Math.max(0, maxRoots - roots.length);
  const full = fresh.length > room;
  const sweeping = scope === 'blocks';
  const canBuild = sweeping || roots.length > 0 || (typed.length > 0 && !full);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (sweeping) {
      if (!loading) onSubmit([]);
      return;
    }
    if (!loading && canBuild && !invalid && !full) onSubmit(typed);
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

  const hint = sweeping
    ? null
    : invalid
      ? `Not an address: ${rejected[0]}${rejected.length > 1 ? ` and ${rejected.length - 1} more` : ''}`
      : full
        ? `Only ${room} more root${room === 1 ? '' : 's'} fit (limit ${maxRoots})`
        : fresh.length > 1
          ? `${fresh.length} new addresses`
          : null;

  return (
    <form className="grid gap-1.5 border-b border-hairline p-2.5" onSubmit={submit}>
      <div className="flex h-6 items-center rounded-ui-sm border border-hairline p-px" role="radiogroup" aria-label="Graph scope">
        {SCOPES.map((option) => (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={scope === option.value}
            title={option.title}
            className={cx(
              'h-full flex-1 cursor-pointer rounded-[2px] border-0 bg-transparent px-2 text-[11px] font-medium text-text-muted',
              scope === option.value && 'bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-accent',
            )}
            onClick={() => onScopeChange(option.value)}
          >
            {option.label}
          </button>
        ))}
      </div>
      <label className="sr-only" htmlFor="q-wallet">Wallet or address</label>
      <Input
        id="q-wallet"
        className="w-full font-mono-ui"
        invalid={!sweeping && (invalid || full)}
        title={hint ?? undefined}
        value={sweeping ? '' : draft}
        disabled={sweeping}
        spellCheck={false}
        autoComplete="off"
        placeholder={sweeping ? 'Every transaction in the block range' : `Paste ${chain?.name ?? 'Ethereum'} ${addressHint()}`}
        onChange={(event) => setDraft(event.target.value)}
        onPaste={paste}
      />
      {hint && (
        <span className={cx('text-[11px]', invalid || full ? 'text-critical' : 'text-text-muted')} role="status">{hint}</span>
      )}
      <Button
        variant="primary"
        type="submit"
        disabled={!canBuild || (!sweeping && (invalid || full)) || loading}
      >
        {loading ? 'Building…' : 'Build graph'}
      </Button>
    </form>
  );
}
