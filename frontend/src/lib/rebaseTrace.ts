import type { Exposure, GraphResponse, TaintInfo } from '../api/types';
import type { TracePayload } from './crossChain';
import { isBridgePlace, placeOf, remotePlace } from './place';

export function rebaseTrace(payload: TracePayload, chain: number, home: number): TracePayload {
  if (chain === home) return payload;
  const at = (id: string): string => {
    if (isBridgePlace(id)) return id;
    const place = placeOf(id);
    if (place.chain === null) return remotePlace(chain, id);
    return place.chain === home ? place.address : id;
  };
  const placed = <T extends { address: string }>(item: T): T => ({ ...item, address: at(item.address) });
  const exposure = (item: Exposure): Exposure => ({ ...item, rows: item.rows.map(placed) });
  const moved = (taint: TaintInfo): TaintInfo => ({
    ...taint,
    seeds: taint.seeds.map(at),
    sinks: taint.sinks.map(at),
    transit: taint.transit.map(at),
    flows: taint.flows.map((flow) => ({ ...flow, chain_id: flow.chain_id ?? chain, from: at(flow.from), to: at(flow.to) })),
    holdings: taint.holdings.map(placed),
    origins: taint.origins?.map(placed),
    risk: taint.risk && {
      ...taint.risk,
      seeds: taint.risk.seeds.map(at),
      exposures: taint.risk.exposures.map(exposure),
      compared: taint.risk.compared.map(exposure),
      verdicts: taint.risk.verdicts.map((verdict) => ({ ...verdict, addresses: verdict.addresses.map(at) })),
      marks: taint.risk.marks.map(placed),
      unopened: taint.risk.unopened.map(placed),
    },
  });
  const { peers = [], taint, crossings, ...near } = payload;
  const own = peers.find((peer) => peer.chain_id === home);
  const base: GraphResponse = own?.graph ?? { nodes: [], edges: [], span: near.span, filled_from_rpc: [], truncated: false };
  return {
    ...base,
    taint: taint && moved(taint),
    crossings,
    peers: [{ chain_id: chain, graph: near }, ...peers.filter((peer) => peer.chain_id !== home)],
  };
}
