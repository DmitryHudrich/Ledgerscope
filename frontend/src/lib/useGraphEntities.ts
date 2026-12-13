import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { registryApi, type GraphEntities, type GraphEntity } from '../api/registry';
import { errorText } from '../components/Modal';
import { parseAddressInput } from './chain';
import { onRegistryChange } from './registryEvents';

const DEBOUNCE_MS = 700;
const MAX_ADDRESSES = 10_000;

export interface EntityOwner {
  id: string;
  name: string;
}

export interface GraphEntitiesState {
  data: GraphEntities | null;
  loading: boolean;
  error: string | null;
  owner: Map<string, EntityOwner>;
  byId: Map<string, GraphEntity>;
  refresh: () => void;
}

export function useGraphEntities(chainId: number | null, addresses: string[], enabled: boolean): GraphEntitiesState {
  const [data, setData] = useState<GraphEntities | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const request = useRef(0);

  const key = useMemo(
    () => [...new Set(addresses.map((address) => address.toLowerCase()))].sort().slice(0, MAX_ADDRESSES).join(','),
    [addresses],
  );

  useEffect(() => {
    if (!enabled || chainId === null || key === '') {
      setData(null);
      setError(null);
      setLoading(false);
      return;
    }
    const id = (request.current += 1);
    setLoading(true);
    const timer = window.setTimeout(() => {
      registryApi.graphEntities(chainId, key.split(','))
        .then((next) => {
          if (request.current !== id) return;
          setData(next);
          setError(null);
        })
        .catch((cause) => {
          if (request.current !== id) return;
          setError(errorText(cause));
        })
        .finally(() => {
          if (request.current === id) setLoading(false);
        });
    }, DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [chainId, enabled, key, tick]);

  const owner = useMemo(() => {
    const map = new Map<string, EntityOwner>();
    for (const graph of data?.entities ?? []) {
      for (const member of graph.members) {
        if (!member.primary) continue;
        map.set(parseAddressInput(member.address) ?? member.address.toLowerCase(), { id: graph.entity.id, name: graph.entity.name });
      }
    }
    return map;
  }, [data]);

  const byId = useMemo(
    () => new Map((data?.entities ?? []).map((graph) => [graph.entity.id, graph] as const)),
    [data],
  );

  const refresh = useCallback(() => setTick((value) => value + 1), []);

  useEffect(() => onRegistryChange(refresh), [refresh]);

  return { data, loading, error, owner, byId, refresh };
}
