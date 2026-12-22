import { useSyncExternalStore } from 'react';

import { labelMarksApi, type LabelMark } from '../api/labelMarks';
import type { GraphResponse } from '../api/types';
import { shortAddress } from './format';

const MAIN_SOURCE = 'main';

let marks: ReadonlyMap<string, LabelMark> = new Map();
let mains = new Map<string, string>();
let hidden = new Map<string, Set<string>>();
let activeChain: number | null = null;
let version = 0;
let session = 0;
const listeners = new Set<() => void>();

const addressKey = (chain: number, address: string) => `${chain}:${address.toLowerCase()}`;
const markKey = (mark: Pick<LabelMark, 'chain_id' | 'address' | 'value'>) => `${addressKey(mark.chain_id, mark.address)}:${mark.value}`;

function publish(next: ReadonlyMap<string, LabelMark>) {
  marks = next;
  mains = new Map();
  hidden = new Map();
  for (const mark of next.values()) {
    const key = addressKey(mark.chain_id, mark.address);
    if (mark.main) mains.set(key, mark.value);
    if (mark.hidden) hidden.set(key, (hidden.get(key) ?? new Set()).add(mark.value));
  }
  version += 1;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useLabelDisplay(): number {
  return useSyncExternalStore(subscribe, () => version);
}

export function setDisplayChain(chain: number | null) {
  activeChain = chain;
}

export async function reloadLabelMarks(): Promise<void> {
  const current = session;
  const list = await labelMarksApi.list();
  if (current === session) publish(new Map(list.map((mark) => [markKey(mark), mark])));
}

export function clearLabelMarks() {
  session += 1;
  publish(new Map());
}

export async function setLabelMark(mark: LabelMark): Promise<void> {
  await labelMarksApi.set(mark);
  const next = new Map(marks);
  if (mark.main) {
    const prefix = `${addressKey(mark.chain_id, mark.address)}:`;
    for (const [key, known] of next) {
      if (!known.main || !key.startsWith(prefix)) continue;
      if (known.hidden || known.confidence !== null || known.evidence !== null) next.set(key, { ...known, main: false });
      else next.delete(key);
    }
  }
  if (mark.hidden || mark.main || mark.confidence !== null || mark.evidence !== null) next.set(markKey(mark), mark);
  else next.delete(markKey(mark));
  publish(next);
}

export function labelMark(chain: number, address: string, value: string): LabelMark | undefined {
  return marks.get(markKey({ chain_id: chain, address, value }));
}

export function isLabelHidden(address: string, value: string, chain: number | null = activeChain): boolean {
  return chain !== null && !!hidden.get(addressKey(chain, address))?.has(value);
}

export function mainLabel(address: string, chain: number | null = activeChain): string | null {
  return chain === null ? null : mains.get(addressKey(chain, address)) ?? null;
}

export function addressName(address: string, lead?: number, tail?: number): string {
  return mainLabel(address) ?? shortAddress(address, lead, tail);
}

export function applyLabelDisplay(graph: GraphResponse, chain: number | null): GraphResponse {
  if (chain === null || (mains.size === 0 && hidden.size === 0)) return graph;
  return {
    ...graph,
    nodes: graph.nodes.map((node) => {
      const key = addressKey(chain, node.address);
      const main = mains.get(key);
      const skip = hidden.get(key);
      if (main === undefined && !skip) return node;
      const shown = skip ? node.labels.filter((label) => !skip.has(label.value)) : node.labels;
      if (main === undefined) return { ...node, labels: shown };
      const first = shown.find((label) => label.value === main) ?? { value: main, source: MAIN_SOURCE };
      return { ...node, labels: [first, ...shown.filter((label) => label !== first)] };
    }),
  };
}
