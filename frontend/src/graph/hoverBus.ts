export interface SharedHover {
  owner: string | null;
  node: string | null;
  link: string | null;
  txs: readonly string[];
}

export interface HoverBus {
  get(): SharedHover;
  set(owner: string, node: string | null, link: string | null, txs?: readonly string[]): void;
  subscribe(listener: () => void): () => void;
}

const EMPTY: SharedHover = { owner: null, node: null, link: null, txs: [] };

export const txKey = (hash: string) => hash.replace(/^0x/, '').toLowerCase();

export function createHoverBus(): HoverBus {
  let state = EMPTY;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set(owner, node, link, txs = []) {
      if (node === null && link === null) {
        if (state.owner !== owner) return;
        state = EMPTY;
      } else {
        if (state.owner === owner && state.node === node && state.link === link) return;
        state = { owner, node, link, txs };
      }
      for (const listener of listeners) listener();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
