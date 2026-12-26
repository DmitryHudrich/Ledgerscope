import type { GraphTag } from '../api/types';
import type { GraphEntity } from '../api/registry';
import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type { GraphModel } from '../graph/model';

const BRIDGE_TAG = 'entity.bridge';
const ARRIVALS_TAG = 'entity.bridge.arrivals';
const BRIDGE_CATEGORY = 'bridge';
const KNOWN_LIST = 'tron-bridges';

export interface BridgeMark {
  name: string | null;
  source: string;
  arrivals: boolean;
}

export type BridgeFlow = 'out' | 'in';

export interface LinkBridge {
  flow: BridgeFlow;
  name: string | null;
}

export type Bridges = ReadonlyMap<string, BridgeMark>;

function isBridgeTag(tag: GraphTag): boolean {
  return tag.key === BRIDGE_TAG || tag.key === ARRIVALS_TAG;
}

export function bridgesOf(models: GraphModel[], entities: Array<ReadonlyMap<string, GraphEntity[]>>): Bridges {
  const out = new Map<string, BridgeMark>();
  for (const model of models) {
    for (const node of model.nodes) {
      const tags = node.tags.filter(isBridgeTag);
      const tag = tags.find((item) => item.source.name === KNOWN_LIST) ?? tags[0];
      if (!tag) continue;
      out.set(node.id, {
        name: tag.source.name === KNOWN_LIST ? tag.note.split(': ')[0] : null,
        source: `${tag.source.kind}:${tag.source.name}`,
        arrivals: tag.key === ARRIVALS_TAG,
      });
    }
  }
  for (const map of entities) {
    for (const [id, graphs] of map) {
      const graph = graphs.find((item) => item.entity.categories.some((category) => category.slug === BRIDGE_CATEGORY));
      if (graph) out.set(id, { name: graph.entity.name, source: 'registry', arrivals: out.get(id)?.arrivals ?? false });
    }
  }
  return out;
}

export function bridgeLinks(model: GraphModel, bridges: Bridges): ReadonlyMap<string, LinkBridge> {
  const out = new Map<string, LinkBridge>();
  if (bridges.size === 0) return out;
  const calls = new Map<string, { caller: string; mark: BridgeMark }>();
  for (const link of model.links) {
    for (const tx of link.txs) {
      const mark = tx.kind === 'contract_interaction' ? bridges.get(tx.contract_address.toLowerCase()) : undefined;
      if (mark && tx.kind === 'contract_interaction') calls.set(tx.tx_hash, { caller: tx.interactor.toLowerCase(), mark });
    }
  }
  for (const link of model.links) {
    if (link.transfers === 0) continue;
    const target = bridges.get(link.target.id);
    const source = bridges.get(link.source.id);
    if (target && source) continue;
    if (target) out.set(link.id, { flow: target.arrivals ? 'in' : 'out', name: target.name });
    else if (source) out.set(link.id, { flow: 'in', name: source.name });
    else {
      for (const tx of link.txs) {
        const call = calls.get(tx.tx_hash);
        if (!call || !tx.succeeded || edgeTransfer(tx) === null || edgeEndpoints(tx)?.from.toLowerCase() !== call.caller) continue;
        out.set(link.id, { flow: call.mark.arrivals ? 'in' : 'out', name: call.mark.name });
        break;
      }
    }
  }
  return out;
}
