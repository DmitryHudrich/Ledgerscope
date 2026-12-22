import { useEffect, useRef, useState } from 'react';
import { fetchRawTransaction, type RawRow } from '../../api/raw';
import { shortHash } from '../../lib/format';
import { CopyAddress } from '../CopyAddress';

const HASH_RE = /^(0x)?[0-9a-f]{64}$/i;
const loaded = new Map<string, Promise<string | null>>();

function field(value: unknown, name: string): string | null {
  if (value === null || typeof value !== 'object') return null;
  const hash = (value as Record<string, unknown>)[name];
  return typeof hash === 'string' && HASH_RE.test(hash) ? hash : null;
}

export function headerHash(header: unknown): string | null {
  return field(header, 'hash') ?? field(header, 'blockID');
}

function loadHash(chainId: number, row: RawRow): Promise<string | null> {
  const key = `${chainId}:${row.block_number}`;
  const known = loaded.get(key);
  if (known) return known;
  const request = fetchRawTransaction(chainId, row.tx_hash, row.block_number)
    .then((found) => headerHash(found.header))
    .catch(() => {
      loaded.delete(key);
      return null;
    });
  loaded.set(key, request);
  return request;
}

export function BlockHash({ chainId, row }: { chainId: number; row: RawRow }) {
  const own = field(row.tx, 'blockHash');
  const [fetched, setFetched] = useState<string | null>(null);
  const host = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const element = host.current;
    if (own || !element) return;
    let live = true;
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      void loadHash(chainId, row).then((hash) => {
        if (live) setFetched(hash);
      });
    });
    observer.observe(element);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, [chainId, own, row]);

  const hash = own ?? fetched;
  return (
    <span ref={host} className="inline-flex items-center gap-0.5 font-mono-ui text-[11.5px]" data-no-i18n>
      {hash ? shortHash(hash) : '—'}
      {hash && <CopyAddress address={hash} />}
    </span>
  );
}
