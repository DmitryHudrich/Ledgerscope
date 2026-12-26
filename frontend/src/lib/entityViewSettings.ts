import { useCallback, useEffect, useState } from 'react';

const KEY = 'ledgerscope:entity-view:v1';
const MAX_KEPT = 5000;
const MAX_OPENED = 20;

interface Stored {
  unowned: boolean;
  neighbors: boolean;
  relate: boolean;
  hover: boolean;
  click: boolean;
  kept: Record<string, string[]>;
  held: Record<string, string[]>;
  opened: Record<string, string[]>;
  route: Record<string, string[]>;
}

function perChain(value: unknown): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  if (typeof value !== 'object' || value === null) return out;
  for (const [chain, ids] of Object.entries(value)) {
    if (Array.isArray(ids)) out[chain] = ids.filter((id): id is string => typeof id === 'string' && id.length <= 64).slice(0, MAX_KEPT);
  }
  return out;
}

function read(): Stored {
  const empty: Stored = { unowned: false, neighbors: false, relate: false, hover: false, click: false, kept: {}, held: {}, opened: {}, route: {} };
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof raw !== 'object' || raw === null) return empty;
    const record = raw as Partial<Record<keyof Stored, unknown>>;
    return { unowned: record.unowned === true, neighbors: record.neighbors === true, relate: record.relate === true, hover: record.hover === true, click: record.click === true, kept: perChain(record.kept), held: perChain(record.held), opened: perChain(record.opened), route: perChain(record.route) };
  } catch {
    return empty;
  }
}

const NOTHING: string[] = [];

export function useEntityViewSettings(chainId: number | null) {
  const [stored, setStored] = useState(read);

  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify(stored));
    } catch {
      return;
    }
  }, [stored]);

  const chain = String(chainId ?? '');
  const kept = stored.kept[chain] ?? NOTHING;

  const toggleKept = useCallback((ids: string[]) => {
    setStored((current) => {
      const known = new Set(current.kept[chain] ?? NOTHING);
      const drop = ids.every((id) => known.has(id));
      for (const id of ids) {
        if (drop) known.delete(id);
        else known.add(id);
      }
      return { ...current, kept: { ...current.kept, [chain]: [...known].slice(-MAX_KEPT) } };
    });
  }, [chain]);

  const setKept = useCallback((ids: string[]) => {
    setStored((current) => ({ ...current, kept: { ...current.kept, [chain]: ids } }));
  }, [chain]);

  const held = stored.held[chain] ?? NOTHING;

  const setHeld = useCallback((ids: string[]) => {
    setStored((current) => {
      const known = current.held[chain] ?? NOTHING;
      const next = ids.slice(0, MAX_KEPT);
      if (next.length === known.length && next.every((id, index) => id === known[index])) return current;
      return { ...current, held: { ...current.held, [chain]: next } };
    });
  }, [chain]);

  const opened = stored.opened[chain] ?? NOTHING;

  const setOpened = useCallback((ids: string[]) => {
    setStored((current) => {
      const known = current.opened[chain] ?? NOTHING;
      const next = ids.slice(-MAX_OPENED);
      if (next.length === known.length && next.every((id, index) => id === known[index])) return current;
      return { ...current, opened: { ...current.opened, [chain]: next } };
    });
  }, [chain]);

  const route = stored.route[chain] ?? NOTHING;

  const setRoute = useCallback((ids: string[]) => {
    setStored((current) => {
      const known = current.route[chain] ?? NOTHING;
      if (ids.length === known.length && ids.every((id, index) => id === known[index])) return current;
      return { ...current, route: { ...current.route, [chain]: ids } };
    });
  }, [chain]);

  const set = useCallback((patch: Partial<Pick<Stored, 'unowned' | 'neighbors' | 'relate' | 'hover' | 'click'>>) => {
    setStored((current) => ({ ...current, ...patch }));
  }, []);

  return { unowned: stored.unowned, neighbors: stored.neighbors, relate: stored.relate, hover: stored.hover, click: stored.click, kept, toggleKept, setKept, held, setHeld, opened, setOpened, route, setRoute, set };
}
