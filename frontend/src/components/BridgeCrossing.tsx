import { useEffect, useState } from 'react';

import { riskApi } from '../api/risk';
import type { ChainInfo, CrossingLink, GraphEdge } from '../api/types';
import { CrossingCard } from './CrossingCard';
import { FormError, errorText } from './Modal';
import { Button } from './ui';

const MAX_TXS = 5;

export function BridgeCrossing({ chainId, chains, txs }: { chainId: number; chains: ChainInfo[]; txs: readonly GraphEdge[] }) {
  const [found, setFound] = useState<CrossingLink[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const wanted = [...new Map(txs.map((tx) => [tx.tx_hash, tx])).values()].slice(0, MAX_TXS);
  const key = wanted.map((tx) => tx.tx_hash).join();

  useEffect(() => {
    setFound(null);
    setError(null);
  }, [key]);

  const look = async () => {
    setBusy(true);
    setError(null);
    try {
      const all = await Promise.all(wanted.map((tx) => riskApi.crossings(tx.chain_id ?? chainId, tx.tx_hash)));
      setFound(all.flat());
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mb-2 grid gap-1.5">
      <Button disabled={busy} onClick={() => void look()}>{busy ? 'Looking…' : 'Find the other side of the bridge'}</Button>
      <FormError message={error} />
      {found?.length === 0 && <p className="m-0 text-[11px] text-text-muted">No order number of a known bridge in these transactions. LayerZero OFT, deBridge, Across, Symbiosis, Butter, Allbridge and THORChain are read so far.</p>}
      {found?.map((crossing) => <CrossingCard key={`${crossing.near.tx_hash}:${crossing.id}`} crossing={crossing} chains={chains} />)}
    </div>
  );
}
