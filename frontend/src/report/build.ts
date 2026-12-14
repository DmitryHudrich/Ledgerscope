import { isUserLabelSource } from '../api/account';
import { edgeEndpoints, edgeFlavor, edgeTransfer, type EdgeFlavor } from '../api/edges';
import { KIND_TITLE, RELATION_TITLE, type EntityLink, type Fact, type Field, type GraphEntity } from '../api/registry';
import type { ChainInfo } from '../api/types';
import type { GraphModel, GraphNode } from '../graph/model';
import { displayAddress } from '../lib/chain';
import type { GraphGroup } from '../lib/groups';
import { ADDRESS_COLUMNS, ENTITY_FIELDS, TRANSFER_COLUMNS, type ReportOptions } from './options';

export interface Table {
  id: string;
  title: string;
  columns: string[];
  numeric: boolean[];
  nowrap: boolean[];
  rows: string[][];
  raw: Record<string, unknown>[];
  note?: string;
}

export type Block =
  | { kind: 'text'; text: string }
  | { kind: 'kv'; rows: Array<[string, string]> }
  | { kind: 'table'; table: Table }
  | { kind: 'image'; src: string; alt: string };

export interface Section {
  id: string;
  title: string;
  level: 1 | 2;
  blocks: Block[];
}

export interface ReportDoc {
  title: string;
  subtitle: string;
  classification: string;
  meta: Array<[string, string]>;
  summary: string;
  sections: Section[];
  generatedAt: Date;
  options: ReportOptions;
}

export interface ReportInput {
  model: GraphModel;
  chain: ChainInfo | null;
  span: { from: number; to: number };
  canvasTitle: string | null;
  selected: string[];
  entities: GraphEntity[];
  owner: Map<string, { id: string; name: string }>;
  fields: Field[];
  groups: GraphGroup[];
  links: EntityLink[];
  snapshot: ((addresses: Set<string>, entities: Set<string>) => string | null) | null;
}

interface Transfer {
  hash: string;
  block: number;
  time: number;
  ok: boolean;
  flavor: EdgeFlavor;
  from: string;
  to: string;
  asset: string | null;
  symbol: string;
  decimals: number;
  amount: bigint | null;
}

interface Sum {
  symbol: string;
  decimals: number;
  amount: bigint;
  count: number;
}

const NOWRAP = new Set([
  'address', 'from', 'to', 'hash', 'time', 'firstSeen', 'lastSeen', 'period', 'block', 'blocks', 'contract',
  'amount', 'inflow', 'outflow', 'internal', 'count', 'txIn', 'txOut', 'depth', 'step', 'confidence',
  'valid', 'recorded', 'observed', 'kind', 'status', 'type', 'risk', 'asset',
]);

const CLASSIFICATION: Record<ReportOptions['classification'], string> = {
  none: '',
  confidential: 'CONFIDENTIAL',
  restricted: 'RESTRICTED',
};

export function exactUnits(raw: bigint, decimals: number, precision: number, thousands: boolean): string {
  const negative = raw < 0n;
  const value = negative ? -raw : raw;
  const base = decimals > 0 ? 10n ** BigInt(decimals) : 1n;
  const whole = (value / base).toString();
  let fraction = decimals > 0 ? (value % base).toString().padStart(decimals, '0') : '';
  if (precision >= 0) fraction = fraction.slice(0, precision);
  fraction = fraction.replace(/0+$/, '');
  const grouped = thousands ? whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',') : whole;
  const shown = fraction ? `${grouped}.${fraction}` : grouped;
  if (shown === '0' && value > 0n) return `${negative ? '-' : ''}<${precision > 0 ? `0.${'0'.repeat(precision - 1)}1` : '1'}`;
  return `${negative ? '-' : ''}${shown}`;
}

export function parseUnits(text: string, decimals: number): bigint | null {
  const clean = text.trim().replace(/,/g, '');
  if (!/^\d+(\.\d+)?$/.test(clean)) return null;
  const [whole, fraction = ''] = clean.split('.');
  const padded = (fraction + '0'.repeat(decimals)).slice(0, decimals);
  return BigInt(whole) * 10n ** BigInt(decimals) + (padded ? BigInt(padded) : 0n);
}

function sensitiveFact(fact: Fact, fields: Field[]): boolean {
  if (!fact.known || fact.redacted) return true;
  return fields.find((field) => field.key === fact.field)?.sensitive ?? true;
}

export function factKeysOf(entities: GraphEntity[]): string[] {
  return [...new Set(entities.flatMap((graph) => graph.facts.map((fact) => fact.field)))].sort();
}

export function buildReport(input: ReportInput, options: ReportOptions): ReportDoc {
  const { model, owner } = input;
  const o = options;
  const time = (seconds: number) => {
    if (!seconds) return '';
    const date = new Date(seconds * 1000);
    if (o.timezone === 'utc') return `${date.toISOString().slice(0, 19).replace('T', ' ')} UTC`;
    const pad = (value: number) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  };
  const addr = (id: string) => {
    const shown = displayAddress(id);
    return o.addressStyle === 'short' && shown.length > 14 ? `${shown.slice(0, 8)}…${shown.slice(-6)}` : shown;
  };
  const amount = (raw: bigint, decimals: number) => exactUnits(raw, decimals, o.precision, o.thousands);
  const sums = (flows: Iterable<Sum>) => [...flows]
    .filter((flow) => flow.amount !== 0n || flow.count > 0)
    .map((flow) => `${amount(flow.amount, flow.decimals)} ${flow.symbol}`)
    .join('; ');
  const assetMeta = new Map(model.stats.assets.map((asset) => [asset.key, asset] as const));
  const labelsOf = (node: GraphNode) => node.systemLabels.filter((label) => {
    if (label.source === 'entity') return false;
    if (o.labelSources === 'user') return isUserLabelSource(label.source);
    if (o.labelSources === 'system') return !isUserLabelSource(label.source);
    return true;
  });
  const entityById = new Map(input.entities.map((graph) => [graph.entity.id, graph] as const));
  const entityName = (address: string) => owner.get(address)?.name ?? '';

  const expandSelected = () => {
    const ids = new Set<string>();
    for (const id of input.selected) {
      if (id.startsWith('entity:')) {
        const graph = entityById.get(id.slice('entity:'.length));
        for (const member of graph?.members ?? []) {
          const key = member.address.toLowerCase();
          if (model.byId.has(key)) ids.add(key);
        }
      } else if (model.byId.has(id)) {
        ids.add(id);
      }
    }
    return ids;
  };

  let missing = 0;
  let chosen: GraphNode[];
  switch (o.addressScope) {
    case 'selected':
      chosen = [...expandSelected()].flatMap((id) => model.byId.get(id) ?? []);
      break;
    case 'selectedNeighbors': {
      const ids = expandSelected();
      for (const id of [...ids]) for (const near of model.neighbors.get(id) ?? []) ids.add(near);
      chosen = [...ids].flatMap((id) => model.byId.get(id) ?? []);
      break;
    }
    case 'entities': {
      const picked = new Set(o.entityIds ?? input.entities.map((graph) => graph.entity.id));
      chosen = model.nodes.filter((node) => {
        const who = owner.get(node.id);
        return who !== undefined && picked.has(who.id);
      });
      break;
    }
    case 'roots':
      chosen = model.nodes.filter((node) => node.root);
      break;
    case 'attributed':
      chosen = model.nodes.filter((node) => owner.has(node.id));
      break;
    case 'unattributed':
      chosen = model.nodes.filter((node) => !owner.has(node.id));
      break;
    case 'labeled':
      chosen = model.nodes.filter((node) => labelsOf(node).length > 0);
      break;
    case 'custom': {
      const wanted = [...new Set(o.customAddresses.split(/[\s,;]+/).map((item) => item.trim().toLowerCase()).filter(Boolean))];
      chosen = wanted.flatMap((id) => model.byId.get(id) ?? model.nodes.find((node) => displayAddress(node.id).toLowerCase() === id) ?? []);
      missing = wanted.length - chosen.length;
      break;
    }
    default:
      chosen = [...model.nodes];
  }
  chosen = chosen.filter((node) => (node.kind === 'contract' ? o.includeContracts : o.includeWallets)
    && node.inCount + node.outCount >= o.minTxCount);
  const volumeOf = (node: GraphNode) => node.valueIn + node.valueOut;
  const label = (node: GraphNode) => labelsOf(node)[0]?.value ?? entityName(node.id) ?? '';
  chosen.sort((a, b) => {
    switch (o.sortAddresses) {
      case 'txs': return b.inCount + b.outCount - (a.inCount + a.outCount);
      case 'first': return (a.firstSeen || Infinity) - (b.firstSeen || Infinity);
      case 'last': return b.lastSeen - a.lastSeen;
      case 'label': return (label(a) || '￿').localeCompare(label(b) || '￿');
      case 'address': return a.id.localeCompare(b.id);
      default: {
        const diff = volumeOf(b) - volumeOf(a);
        return diff > 0n ? 1 : diff < 0n ? -1 : b.inCount + b.outCount - (a.inCount + a.outCount);
      }
    }
  });
  const totalChosen = chosen.length;
  if (o.maxAddresses > 0) chosen = chosen.slice(0, o.maxAddresses);
  const inSet = new Set(chosen.map((node) => node.id));

  const symbols = new Set(o.assetSymbols.split(/[\s,;]+/).map((item) => item.trim().toLowerCase()).filter(Boolean));
  const fromDay = o.dateFrom ? Date.parse(`${o.dateFrom}T00:00:00Z`) / 1000 : null;
  const toDay = o.dateTo ? Date.parse(`${o.dateTo}T23:59:59Z`) / 1000 : null;
  const seen = new Set<string>();
  const every: Transfer[] = [];
  for (const link of model.links) {
    for (const tx of link.txs) {
      const ends = edgeEndpoints(tx);
      if (!ends) continue;
      const flavor = edgeFlavor(tx);
      const moved = edgeTransfer(tx);
      const from = ends.from.toLowerCase();
      const to = ends.to.toLowerCase();
      const key = `${tx.tx_hash}|${from}|${to}|${moved?.key ?? flavor}|${moved?.amount ?? ''}`;
      if (seen.has(key)) continue;
      seen.add(key);
      every.push({
        hash: tx.tx_hash,
        block: tx.block_number,
        time: tx.timestamp,
        ok: tx.succeeded,
        flavor,
        from,
        to,
        asset: moved?.key ?? null,
        symbol: moved?.symbol ?? '',
        decimals: moved?.decimals ?? 0,
        amount: moved?.amount ?? null,
      });
    }
  }
  const passes = (transfer: Transfer) => {
    if (!transfer.ok && !o.includeFailed) return false;
    if (transfer.flavor === 'protocol') return false;
    if (transfer.flavor === 'swap' && !o.includeSwaps) return false;
    if (transfer.flavor === 'call' && !o.includeCalls) return false;
    if (transfer.flavor === 'deployment' && !o.includeDeployments) return false;
    if (o.assetFilter === 'native' && transfer.flavor !== 'native') return false;
    if (o.assetFilter === 'tokens' && transfer.flavor !== 'token') return false;
    if (symbols.size > 0 && !symbols.has(transfer.symbol.toLowerCase())) return false;
    if (fromDay !== null && transfer.time < fromDay) return false;
    if (toDay !== null && transfer.time > toDay) return false;
    if (o.minAmount.trim()) {
      if (transfer.amount === null) return false;
      const floor = parseUnits(o.minAmount, transfer.decimals);
      if (floor !== null && transfer.amount < floor) return false;
    }
    return true;
  };
  const touching = every.filter((transfer) => passes(transfer) && (inSet.has(transfer.from) || inSet.has(transfer.to)));
  const scoped = o.transferScope === 'between'
    ? touching.filter((transfer) => inSet.has(transfer.from) && inSet.has(transfer.to))
    : touching;
  const valued = scoped.filter((transfer) => transfer.amount !== null && transfer.asset !== null);

  const sections: Section[] = [];
  const table = (id: string, title: string, columns: Array<[string, string, boolean?]>, rows: Array<Record<string, unknown>>, note?: string): Table => ({
    id,
    title,
    columns: columns.map(([, name]) => name),
    numeric: columns.map(([, , numeric]) => numeric ?? false),
    nowrap: columns.map(([key, , numeric]) => (numeric ?? false) || NOWRAP.has(key)),
    rows: rows.map((row) => columns.map(([key]) => String(row[key] ?? ''))),
    raw: rows.map((row) => Object.fromEntries(columns.map(([key, name]) => [name, row[`raw:${key}`] ?? row[key] ?? null]))),
    note,
  });

  if (o.snapshot && input.snapshot && o.format !== 'csv' && o.format !== 'json' && chosen.length > 0) {
    const ownersInSet = new Set(chosen.flatMap((node) => owner.get(node.id)?.id ?? []));
    const src = input.snapshot(inSet, ownersInSet);
    if (src) sections.push({ id: 'graph', title: 'Graph of the addresses in this report', level: 1, blocks: [{ kind: 'image', src, alt: 'Graph of the addresses in this report' }] });
  }

  if (o.stats) {
    const stats = model.stats;
    sections.push({
      id: 'overview',
      title: 'Overview',
      level: 1,
      blocks: [{
        kind: 'kv',
        rows: [
          ['Chain', input.chain ? `${input.chain.name} (${input.chain.chain_id})` : 'Unknown'],
          ['Blocks', `${input.span.from} – ${input.span.to}`],
          ['Activity window', stats.firstSeen ? `${time(stats.firstSeen)} – ${time(stats.lastSeen)}` : '—'],
          ['Addresses on the canvas', String(stats.nodes)],
          ['Addresses in this report', `${chosen.length}${totalChosen > chosen.length ? ` of ${totalChosen} (limit)` : ''}${missing > 0 ? `, ${missing} requested addresses are not on the canvas` : ''}`],
          ['Transactions on the canvas', String(stats.txs)],
          ['Transfers in this report', String(scoped.length)],
          ['Entities among the addresses', String(new Set(chosen.flatMap((node) => owner.get(node.id)?.id ?? [])).size)],
          ['Failed transactions on the canvas', String(stats.failedTxs)],
        ],
      }],
    });
  }

  if (o.totals && valued.length > 0) {
    const flows = new Map<string, { symbol: string; decimals: number; inflow: bigint; outflow: bigint; internal: bigint; count: number }>();
    for (const transfer of valued) {
      const key = transfer.asset as string;
      const flow = flows.get(key) ?? { symbol: transfer.symbol, decimals: transfer.decimals, inflow: 0n, outflow: 0n, internal: 0n, count: 0 };
      const amountOf = transfer.amount as bigint;
      const fromIn = inSet.has(transfer.from);
      const toIn = inSet.has(transfer.to);
      if (fromIn && toIn) flow.internal += amountOf;
      else if (toIn) flow.inflow += amountOf;
      else flow.outflow += amountOf;
      flow.count += 1;
      flows.set(key, flow);
    }
    const rows = [...flows.entries()].map(([key, flow]) => ({
      asset: flow.symbol,
      contract: key,
      count: flow.count,
      inflow: amount(flow.inflow, flow.decimals),
      'raw:inflow': flow.inflow.toString(),
      outflow: amount(flow.outflow, flow.decimals),
      'raw:outflow': flow.outflow.toString(),
      internal: amount(flow.internal, flow.decimals),
      'raw:internal': flow.internal.toString(),
    }));
    sections.push({
      id: 'totals',
      title: 'Totals per asset',
      level: 1,
      blocks: [{
        kind: 'table',
        table: table('totals', 'Totals per asset', [['asset', 'Asset'], ['contract', 'Asset id'], ['count', 'Transfers', true], ['inflow', 'Into the set', true], ['outflow', 'Out of the set', true], ['internal', 'Within the set', true]], rows,
          o.transferScope === 'between' ? 'Only transfers between the chosen addresses are counted, so every amount is internal.' : undefined),
      }],
    });
  }

  if (o.addressTable && chosen.length > 0) {
    const cols = o.addressColumns;
    const columns: Array<[string, string, boolean?]> = [['address', 'Address']];
    if (cols.labels) columns.push(['labels', 'Labels']);
    if (cols.entity) columns.push(['entity', 'Entity']);
    if (cols.role) columns.push(['role', 'Role']);
    if (cols.kind) columns.push(['kind', 'Kind']);
    if (cols.root) columns.push(['root', 'Root']);
    if (cols.depth) columns.push(['depth', 'Depth', true]);
    if (cols.txIn) columns.push(['txIn', 'Tx in', true]);
    if (cols.txOut) columns.push(['txOut', 'Tx out', true]);
    if (cols.received) columns.push(['received', 'Received']);
    if (cols.sent) columns.push(['sent', 'Sent']);
    if (cols.net) columns.push(['net', 'Net']);
    if (cols.counterparties) columns.push(['counterparties', 'Counterparties', true]);
    if (cols.firstSeen) columns.push(['firstSeen', 'First seen']);
    if (cols.lastSeen) columns.push(['lastSeen', 'Last seen']);
    if (cols.blocks) columns.push(['blocks', 'Blocks']);
    if (cols.tags) columns.push(['tags', 'Tags']);
    if (cols.taint) columns.push(['taint', 'Taint']);
    if (cols.groups) columns.push(['groups', 'Groups']);
    const groupsOf = new Map<string, string[]>();
    for (const group of input.groups) for (const id of group.nodes) groupsOf.set(id, [...(groupsOf.get(id) ?? []), group.name]);
    const rows = chosen.map((node) => {
      const who = owner.get(node.id);
      const member = who ? entityById.get(who.id)?.members.find((item) => item.address.toLowerCase() === node.id) : undefined;
      const net = new Map<string, Sum>();
      for (const flow of node.assetsIn.values()) net.set(flow.key, { symbol: flow.symbol, decimals: flow.decimals, amount: flow.amount, count: flow.count });
      for (const flow of node.assetsOut.values()) {
        const known = net.get(flow.key) ?? { symbol: flow.symbol, decimals: flow.decimals, amount: 0n, count: 0 };
        net.set(flow.key, { ...known, amount: known.amount - flow.amount, count: known.count + flow.count });
      }
      return {
        address: addr(node.id),
        'raw:address': node.id,
        labels: labelsOf(node).map((item) => item.value).join('; '),
        entity: who?.name ?? '',
        role: member ? `${member.role}${member.path !== 'direct' ? ` via ${member.path}` : ''}` : '',
        kind: node.kind === 'contract' ? 'contract' : 'wallet',
        root: node.root ? 'yes' : '',
        depth: node.depth,
        txIn: node.inCount,
        txOut: node.outCount,
        received: sums(node.assetsIn.values()),
        sent: sums(node.assetsOut.values()),
        net: sums(net.values()),
        counterparties: node.degree,
        firstSeen: time(node.firstSeen),
        lastSeen: time(node.lastSeen),
        blocks: node.firstBlock ? `${node.firstBlock} – ${node.lastBlock}` : '',
        tags: [...new Set(node.tags.map((tag) => tag.key))].join(', '),
        taint: node.taint ? `${node.taint}${node.taintStep !== null ? ` · step ${node.taintStep}` : ''}` : '',
        groups: (groupsOf.get(node.id) ?? []).join(', '),
      };
    });
    sections.push({
      id: 'addresses',
      title: 'Addresses',
      level: 1,
      blocks: [{ kind: 'table', table: table('addresses', 'Addresses', columns, rows, 'Received, sent and counts cover all the transactions on the canvas, not only the filtered ones.') }],
    });
  }

  if (o.byEntity) {
    const per = new Map<string, { name: string; addresses: Set<string>; received: Map<string, Sum>; sent: Map<string, Sum>; count: number }>();
    for (const node of chosen) {
      const who = owner.get(node.id);
      if (!who || (o.entityIds !== null && !o.entityIds.includes(who.id))) continue;
      const item = per.get(who.id) ?? { name: who.name, addresses: new Set(), received: new Map(), sent: new Map(), count: 0 };
      item.addresses.add(node.id);
      per.set(who.id, item);
    }
    for (const transfer of valued) {
      const add = (map: Map<string, Sum>) => {
        const known = map.get(transfer.asset as string) ?? { symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0 };
        map.set(transfer.asset as string, { ...known, amount: known.amount + (transfer.amount as bigint), count: known.count + 1 });
      };
      const from = owner.get(transfer.from);
      const to = owner.get(transfer.to);
      if (from && from.id === to?.id) continue;
      const sender = from ? per.get(from.id) : undefined;
      const receiver = to ? per.get(to.id) : undefined;
      if (sender) { add(sender.sent); sender.count += 1; }
      if (receiver) { add(receiver.received); receiver.count += 1; }
    }
    if (per.size > 0) {
      const rows = [...per.entries()].map(([id, item]) => {
        const graph = entityById.get(id);
        return {
          entity: item.name,
          kind: graph ? KIND_TITLE[graph.entity.kind] : '',
          risk: graph?.entity.risk ?? '',
          addresses: item.addresses.size,
          transfers: item.count,
          received: sums(item.received.values()),
          sent: sums(item.sent.values()),
        };
      });
      sections.push({
        id: 'by-entity',
        title: 'Aggregated by entity',
        level: 1,
        blocks: [{ kind: 'table', table: table('by_entity', 'Aggregated by entity', [['entity', 'Entity'], ['kind', 'Kind'], ['risk', 'Risk'], ['addresses', 'Addresses', true], ['transfers', 'Transfers', true], ['received', 'Received'], ['sent', 'Sent']], rows, 'Transfers inside one entity are left out.') }],
      });
    }
  }

  if (o.entityFlows) {
    const flows = new Map<string, { from: string; to: string; symbol: string; decimals: number; amount: bigint; count: number; first: number; last: number }>();
    for (const transfer of valued) {
      const from = owner.get(transfer.from);
      const to = owner.get(transfer.to);
      if (!from && !to) continue;
      const fromName = from?.name ?? 'unattributed';
      const toName = to?.name ?? 'unattributed';
      if (from && from.id === to?.id) continue;
      const key = `${fromName}|${toName}|${transfer.asset}`;
      const flow = flows.get(key) ?? { from: fromName, to: toName, symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0, first: Infinity, last: 0 };
      flow.amount += transfer.amount as bigint;
      flow.count += 1;
      flow.first = Math.min(flow.first, transfer.time);
      flow.last = Math.max(flow.last, transfer.time);
      flows.set(key, flow);
    }
    if (flows.size > 0) {
      const rows = [...flows.values()].sort((a, b) => b.count - a.count).map((flow) => ({
        from: flow.from,
        to: flow.to,
        asset: flow.symbol,
        amount: amount(flow.amount, flow.decimals),
        'raw:amount': flow.amount.toString(),
        count: flow.count,
        period: `${time(flow.first)} – ${time(flow.last)}`,
      }));
      sections.push({
        id: 'entity-flows',
        title: 'Flows between entities',
        level: 1,
        blocks: [{ kind: 'table', table: table('entity_flows', 'Flows between entities', [['from', 'From'], ['to', 'To'], ['asset', 'Asset'], ['amount', 'Amount', true], ['count', 'Transfers', true], ['period', 'Period']], rows) }],
      });
    }
  }

  if (o.counterparties) {
    const per = new Map<string, { count: number; sums: Map<string, Sum> }>();
    for (const transfer of touching) {
      const other = inSet.has(transfer.from) && !inSet.has(transfer.to) ? transfer.to : !inSet.has(transfer.from) && inSet.has(transfer.to) ? transfer.from : null;
      if (!other) continue;
      const item = per.get(other) ?? { count: 0, sums: new Map() };
      item.count += 1;
      if (transfer.amount !== null && transfer.asset) {
        const known = item.sums.get(transfer.asset) ?? { symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0 };
        item.sums.set(transfer.asset, { ...known, amount: known.amount + transfer.amount, count: known.count + 1 });
      }
      per.set(other, item);
    }
    if (per.size > 0) {
      const rows = [...per.entries()].sort((a, b) => b[1].count - a[1].count).slice(0, Math.max(o.topN, 1)).map(([id, item]) => {
        const node = model.byId.get(id);
        return {
          address: addr(id),
          'raw:address': id,
          label: node ? labelsOf(node).map((entry) => entry.value).join('; ') : '',
          entity: entityName(id),
          transfers: item.count,
          volume: sums(item.sums.values()),
        };
      });
      sections.push({
        id: 'counterparties',
        title: `Top ${rows.length} outside counterparties`,
        level: 1,
        blocks: [{ kind: 'table', table: table('counterparties', 'Outside counterparties', [['address', 'Address'], ['label', 'Labels'], ['entity', 'Entity'], ['transfers', 'Transfers', true], ['volume', 'Volume']], rows) }],
      });
    }
  }

  if (o.timeBuckets !== 'none' && valued.length > 0) {
    const bucket = (seconds: number) => {
      const date = new Date(seconds * 1000);
      if (o.timeBuckets === 'month') return date.toISOString().slice(0, 7);
      if (o.timeBuckets === 'week') {
        const day = (date.getUTCDay() + 6) % 7;
        return new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate() - day)).toISOString().slice(0, 10);
      }
      return date.toISOString().slice(0, 10);
    };
    const buckets = new Map<string, { period: string; symbol: string; decimals: number; amount: bigint; count: number }>();
    for (const transfer of valued) {
      const period = bucket(transfer.time);
      const key = `${period}|${transfer.asset}`;
      const item = buckets.get(key) ?? { period, symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0 };
      item.amount += transfer.amount as bigint;
      item.count += 1;
      buckets.set(key, item);
    }
    const rows = [...buckets.values()].sort((a, b) => a.period.localeCompare(b.period) || a.symbol.localeCompare(b.symbol)).map((item) => ({
      period: item.period,
      asset: item.symbol,
      count: item.count,
      amount: amount(item.amount, item.decimals),
      'raw:amount': item.amount.toString(),
    }));
    const unit = o.timeBuckets === 'week' ? 'week (from Monday, UTC)' : o.timeBuckets === 'month' ? 'month (UTC)' : 'day (UTC)';
    sections.push({
      id: 'timeline',
      title: `Activity per ${unit}`,
      level: 1,
      blocks: [{ kind: 'table', table: table('timeline', 'Activity over time', [['period', 'Period'], ['asset', 'Asset'], ['count', 'Transfers', true], ['amount', 'Amount', true]], rows) }],
    });
  }

  if (o.transfers === 'aggregated' || o.transfers === 'both') {
    const pairs = new Map<string, { from: string; to: string; symbol: string; decimals: number; amount: bigint; count: number; first: number; last: number }>();
    for (const transfer of valued) {
      const key = `${transfer.from}|${transfer.to}|${transfer.asset}`;
      const pair = pairs.get(key) ?? { from: transfer.from, to: transfer.to, symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0, first: Infinity, last: 0 };
      pair.amount += transfer.amount as bigint;
      pair.count += 1;
      pair.first = Math.min(pair.first, transfer.time);
      pair.last = Math.max(pair.last, transfer.time);
      pairs.set(key, pair);
    }
    const rows = [...pairs.values()].sort((a, b) => (b.amount === a.amount ? b.count - a.count : b.amount > a.amount ? 1 : -1)).map((pair) => ({
      from: addr(pair.from),
      'raw:from': pair.from,
      fromEntity: entityName(pair.from),
      to: addr(pair.to),
      'raw:to': pair.to,
      toEntity: entityName(pair.to),
      asset: pair.symbol,
      amount: amount(pair.amount, pair.decimals),
      'raw:amount': pair.amount.toString(),
      count: pair.count,
      period: `${time(pair.first)} – ${time(pair.last)}`,
    }));
    if (rows.length > 0) {
      sections.push({
        id: 'pairs',
        title: 'Transfers aggregated per pair',
        level: 1,
        blocks: [{ kind: 'table', table: table('pairs', 'Transfers per pair', [['from', 'From'], ['fromEntity', 'From entity'], ['to', 'To'], ['toEntity', 'To entity'], ['asset', 'Asset'], ['amount', 'Amount', true], ['count', 'Transfers', true], ['period', 'Period']], rows) }],
      });
    }
  }

  if (o.transfers === 'detailed' || o.transfers === 'both') {
    const list = [...scoped];
    if (o.transferSort === 'timeDesc') list.sort((a, b) => b.time - a.time);
    else if (o.transferSort === 'amount') list.sort((a, b) => ((b.amount ?? 0n) > (a.amount ?? 0n) ? 1 : (b.amount ?? 0n) < (a.amount ?? 0n) ? -1 : 0));
    else list.sort((a, b) => a.time - b.time);
    const cut = o.maxTransfers > 0 ? list.slice(0, o.maxTransfers) : list;
    const cols = o.transferColumns;
    const columns: Array<[string, string, boolean?]> = (Object.keys(TRANSFER_COLUMNS) as Array<keyof typeof TRANSFER_COLUMNS>)
      .filter((key) => cols[key])
      .map((key) => [key, TRANSFER_COLUMNS[key], key === 'amount' || key === 'block']);
    const rows = cut.map((transfer) => ({
      time: time(transfer.time),
      'raw:time': transfer.time,
      block: transfer.block,
      hash: transfer.hash,
      from: addr(transfer.from),
      'raw:from': transfer.from,
      fromEntity: entityName(transfer.from),
      to: addr(transfer.to),
      'raw:to': transfer.to,
      toEntity: entityName(transfer.to),
      asset: transfer.symbol,
      amount: transfer.amount === null ? '' : amount(transfer.amount, transfer.decimals),
      'raw:amount': transfer.amount?.toString() ?? null,
      type: transfer.flavor,
      status: transfer.ok ? 'ok' : 'failed',
    }));
    sections.push({
      id: 'transfers',
      title: 'Transfers',
      level: 1,
      blocks: [{ kind: 'table', table: table('transfers', 'Transfers', columns, rows, list.length > cut.length ? `Showing the first ${cut.length} of ${list.length} transfers.` : undefined) }],
    });
  }

  if (o.entities) {
    const wanted = (o.entityScope === 'all'
      ? input.entities
      : input.entities.filter((graph) => graph.members.some((member) => inSet.has(member.address.toLowerCase()))))
      .filter((graph) => o.entityIds === null || o.entityIds.includes(graph.entity.id));
    if (wanted.length > 0) {
      sections.push({ id: 'entities', title: 'Entities', level: 1, blocks: [{ kind: 'text', text: `${wanted.length} entities.` }] });
      const f = o.entityFields;
      for (const graph of wanted) {
        const entity = graph.entity;
        const rows: Array<[string, string]> = [];
        if (f.kind) rows.push([ENTITY_FIELDS.kind, KIND_TITLE[entity.kind]]);
        if (f.categories && entity.categories.length > 0) rows.push([ENTITY_FIELDS.categories, entity.categories.map((category) => category.name).join(', ')]);
        if (f.risk) rows.push([ENTITY_FIELDS.risk, entity.risk ?? 'not rated']);
        if (f.scope) rows.push([ENTITY_FIELDS.scope, entity.scope.kind]);
        if (f.sharedWith && entity.shared_with.length > 0) rows.push([ENTITY_FIELDS.sharedWith, entity.shared_with.map((team) => team.name).join(', ')]);
        if (f.aliases && entity.aliases.length > 0) rows.push([ENTITY_FIELDS.aliases, entity.aliases.join(', ')]);
        if (f.parent && entity.parent) rows.push([ENTITY_FIELDS.parent, entity.parent.name]);
        if (f.jurisdiction && entity.jurisdiction) rows.push([ENTITY_FIELDS.jurisdiction, entity.jurisdiction]);
        if (f.website && entity.website) rows.push([ENTITY_FIELDS.website, entity.website]);
        if (f.description && entity.description) rows.push([ENTITY_FIELDS.description, entity.description]);
        const blocks: Block[] = [{ kind: 'kv', rows }];
        if (f.members) {
          const members = graph.members.filter((member) => o.entityScope === 'all' || inSet.has(member.address.toLowerCase()));
          const columns: Array<[string, string, boolean?]> = [['address', 'Address']];
          if (f.memberRole) columns.push(['role', 'Role'], ['path', 'Path']);
          if (f.memberProvenance) columns.push(['method', 'Method'], ['source', 'Source'], ['confidence', 'Confidence', true]);
          if (f.memberProvenance && o.sensitive) columns.push(['evidence', 'Evidence']);
          blocks.push({
            kind: 'table',
            table: table(`members_${entity.id}`, `${entity.name}: addresses`, columns, members.map((member) => ({
              address: addr(member.address.toLowerCase()),
              'raw:address': member.address,
              role: member.role,
              path: member.path,
              method: member.provenance.method,
              source: `${member.provenance.source_kind}: ${member.provenance.source_name}`,
              confidence: member.provenance.confidence.toFixed(2),
              evidence: member.provenance.evidence,
            }))),
          });
        }
        if (o.facts) {
          const facts = graph.facts
            .filter((fact) => o.factKeys === null || o.factKeys.includes(fact.field))
            .filter((fact) => o.sensitive || !sensitiveFact(fact, input.fields));
          const hidden = graph.facts.filter((fact) => o.factKeys === null || o.factKeys.includes(fact.field)).length - facts.length;
          if (facts.length > 0) {
            const columns: Array<[string, string, boolean?]> = [['field', 'Field'], ['value', 'Value'], ['observed', 'Observed']];
            if (o.factProvenance) columns.push(['method', 'Method'], ['source', 'Source'], ['confidence', 'Confidence', true]);
            if (o.factProvenance && o.sensitive) columns.push(['evidence', 'Evidence']);
            blocks.push({
              kind: 'table',
              table: table(`facts_${entity.id}`, `${entity.name}: facts`, columns, facts.map((fact) => ({
                field: input.fields.find((field) => field.key === fact.field)?.label ?? fact.field,
                value: fact.redacted ? 'hidden from you' : fact.value ?? '',
                observed: fact.observed_at?.slice(0, 10) ?? '',
                method: fact.provenance.method,
                source: `${fact.provenance.source_kind}: ${fact.provenance.source_name}`,
                confidence: fact.provenance.confidence.toFixed(2),
                evidence: fact.provenance.evidence,
              })), hidden > 0 ? `${hidden} sensitive facts are left out.` : undefined),
            });
          } else if (hidden > 0) {
            blocks.push({ kind: 'text', text: `${hidden} sensitive facts are left out.` });
          }
        }
        sections.push({ id: `entity-${entity.id}`, title: entity.name, level: 2, blocks });
      }
    }
  }

  const reported = (o.entityScope === 'all'
    ? input.entities
    : input.entities.filter((graph) => graph.members.some((member) => inSet.has(member.address.toLowerCase()))))
    .filter((graph) => o.entityIds === null || o.entityIds.includes(graph.entity.id));
  const reportedIds = new Set(reported.map((graph) => graph.entity.id));

  if (o.relations) {
    const seenRelations = new Set<string>();
    const relations = reported.flatMap((graph) => graph.relations).filter((relation) => {
      if (seenRelations.has(relation.id)) return false;
      seenRelations.add(relation.id);
      return reportedIds.has(relation.from.id) || reportedIds.has(relation.to.id);
    });
    if (relations.length > 0) {
      const factIndex = new Map(input.entities.flatMap((graph) => graph.facts.map((fact) => [fact.id, { fact, entity: graph.entity.name, entityId: graph.entity.id }] as const)));
      const fieldLabel = (key: string) => input.fields.find((field) => field.key === key)?.label ?? key;
      const shown = (fact: Fact) => {
        if (fact.redacted || fact.value === null) return 'hidden from you';
        return !o.sensitive && sensitiveFact(fact, input.fields) ? 'hidden, sensitive' : fact.value;
      };
      const basisOf = (ids: string[]) => ids.flatMap((id) => {
        const found = factIndex.get(id);
        return found ? [`${found.entity} · ${fieldLabel(found.fact.field)}: ${shown(found.fact)}`] : [];
      });
      const matchingOf = (fromId: string, toId: string, skip: Set<string>) => {
        const from = input.entities.find((graph) => graph.entity.id === fromId)?.facts ?? [];
        const to = input.entities.find((graph) => graph.entity.id === toId)?.facts ?? [];
        const out: string[] = [];
        for (const a of from) {
          if (a.value === null || skip.has(a.id)) continue;
          const b = to.find((fact) => fact.field === a.field && fact.value !== null && fact.value.trim().toLowerCase() === (a.value ?? '').trim().toLowerCase());
          if (b && !skip.has(b.id)) out.push(`${fieldLabel(a.field)}: ${shown(a)}`);
        }
        return [...new Set(out)];
      };
      const rows = relations.map((relation) => ({
        facts: basisOf(relation.fact_ids ?? []).join('; '),
        matching: matchingOf(relation.from.id, relation.to.id, new Set(relation.fact_ids ?? [])).join('; '),
        from: relation.from.name,
        kind: RELATION_TITLE[relation.kind],
        to: relation.to.name,
        method: relation.provenance.method,
        source: `${relation.provenance.source_kind}: ${relation.provenance.source_name}`,
        confidence: relation.provenance.confidence.toFixed(2),
        evidence: relation.provenance.evidence || '—',
        valid: relation.valid_from || relation.valid_to ? `${relation.valid_from?.slice(0, 10) ?? '…'} – ${relation.valid_to?.slice(0, 10) ?? '…'}` : '',
        recorded: relation.created_at.slice(0, 10),
      }));
      sections.push({
        id: 'relations',
        title: 'Relations between entities',
        level: 1,
        blocks: [
          { kind: 'text', text: 'Each relation was recorded by an analyst, a provider or a heuristic. The basis columns say how it was established and what it rests on: the facts the author pointed to, the identity data both entities share, and the written evidence.' },
          {
            kind: 'table',
            table: table('relations', 'Relations between entities', [['from', 'From'], ['kind', 'Relation'], ['to', 'To'], ['method', 'Basis'], ['facts', 'Facts it rests on'], ['matching', 'Matching data'], ['evidence', 'Evidence'], ['source', 'Source'], ['confidence', 'Confidence', true], ['valid', 'Valid'], ['recorded', 'Recorded']], rows),
          },
        ],
      });
    }
  }

  if (o.entityLinks) {
    const names = new Map(input.entities.map((graph) => [graph.entity.id, graph.entity.name] as const));
    const seenLinks = new Set<string>();
    const links = input.links.filter((link) => {
      if (link.kind !== 'field') return false;
      if (!reportedIds.has(link.from) && !reportedIds.has(link.to)) return false;
      const key = [link.from, link.to].sort().join('|') + `|${link.key}|${link.value ?? ''}`;
      if (seenLinks.has(key)) return false;
      seenLinks.add(key);
      return true;
    });
    if (links.length > 0) {
      let hidden = 0;
      const rows = links.map((link) => {
        const field = input.fields.find((item) => item.key === link.key);
        const secret = !field || field.sensitive;
        if (secret && !o.sensitive) hidden += 1;
        return {
          from: names.get(link.from) ?? link.from,
          to: names.get(link.to) ?? link.to,
          basis: `Same ${field?.label ?? link.label}`,
          value: secret && !o.sensitive ? 'hidden, sensitive' : link.value ?? '',
        };
      });
      sections.push({
        id: 'shared-data',
        title: 'Links from shared identity data',
        level: 1,
        blocks: [
          { kind: 'text', text: 'These entities carry the same value in an identity field. This is a lead, not a recorded relation.' },
          { kind: 'table', table: table('shared_data', 'Links from shared identity data', [['from', 'Entity'], ['to', 'Entity'], ['basis', 'Basis'], ['value', 'Shared value']], rows, hidden > 0 ? `${hidden} values of sensitive fields are hidden.` : undefined) },
        ],
      });
    }
  }

  if (o.labels) {
    const rows = chosen.flatMap((node) => labelsOf(node).map((item) => ({
      address: addr(node.id),
      'raw:address': node.id,
      label: item.value,
      source: item.source,
      kind: isUserLabelSource(item.source) ? 'analyst' : 'provider',
    })));
    if (rows.length > 0) {
      sections.push({
        id: 'labels',
        title: 'Labels',
        level: 1,
        blocks: [{ kind: 'table', table: table('labels', 'Labels', [['address', 'Address'], ['label', 'Label'], ['source', 'Source'], ['kind', 'Kind']], rows) }],
      });
    }
  }

  if (o.taint) {
    const tainted = chosen.filter((node) => node.taint !== null);
    if (tainted.length > 0) {
      const money = (values: Map<string, bigint>) => [...values.entries()]
        .map(([key, raw]) => {
          const meta = assetMeta.get(key);
          return `${amount(raw, meta?.decimals ?? 0)} ${meta?.symbol ?? key}`;
        })
        .join('; ');
      const rows = tainted.map((node) => ({
        address: addr(node.id),
        'raw:address': node.id,
        entity: entityName(node.id),
        role: node.taint ?? '',
        step: node.taintStep ?? '',
        received: money(node.taintIn),
        held: money(node.taintHeld),
        funded: money(node.taintFunded),
      }));
      sections.push({
        id: 'taint',
        title: 'Taint',
        level: 1,
        blocks: [{ kind: 'table', table: table('taint', 'Taint', [['address', 'Address'], ['entity', 'Entity'], ['role', 'Role'], ['step', 'Step', true], ['received', 'Tainted in'], ['held', 'Held'], ['funded', 'Passed on']], rows) }],
      });
    }
  }

  if (o.groups && input.groups.length > 0) {
    const rows = input.groups.map((group) => ({
      name: group.name,
      addresses: group.nodes.filter((id) => !id.startsWith('entity:')).length,
      inReport: group.nodes.filter((id) => inSet.has(id)).length,
      transactions: group.txs.length,
    }));
    sections.push({
      id: 'groups',
      title: 'Canvas groups',
      level: 1,
      blocks: [{ kind: 'table', table: table('groups', 'Canvas groups', [['name', 'Group'], ['addresses', 'Addresses', true], ['inReport', 'In this report', true], ['transactions', 'Transactions', true]], rows) }],
    });
  }

  if (o.methodology) {
    const sources = [...new Set(chosen.flatMap((node) => labelsOf(node).map((item) => item.source)))].sort();
    const heuristics = [...new Set(chosen.flatMap((node) => node.tags.map((tag) => `${tag.source.name} v${tag.source.version}`)))].sort();
    sections.push({
      id: 'method',
      title: 'Method and sources',
      level: 1,
      blocks: [
        { kind: 'text', text: `Transactions come from ${input.chain?.name ?? 'the chain'} blocks ${input.span.from}–${input.span.to} as loaded on the canvas. Amounts are exact on-chain values in each asset's own units, rounded to ${o.precision < 0 ? 'full precision' : `${o.precision} decimals`} for display. Times are ${o.timezone === 'utc' ? 'in UTC' : 'in the viewer\'s local time zone'}.` },
        { kind: 'text', text: 'Entity attribution comes from the registry: direct attributions, cluster attributions and propagation along clusters. Each attribution and fact carries its own method, source and confidence.' },
        { kind: 'kv', rows: [['Label sources', sources.join(', ') || 'none'], ['Heuristics', heuristics.join(', ') || 'none'], ['Sensitive data', o.sensitive ? 'included' : 'left out (sensitive and unregistered facts, evidence behind attributions and facts)']] },
      ],
    });
  }

  const meta: Array<[string, string]> = [];
  if (o.caseRef) meta.push(['Case', o.caseRef]);
  if (o.author) meta.push(['Prepared by', o.author]);
  if (input.canvasTitle) meta.push(['Canvas', input.canvasTitle]);
  if (input.chain) meta.push(['Chain', input.chain.name]);
  meta.push(['Generated', time(Math.floor(Date.now() / 1000))]);

  return {
    title: o.title || 'Report',
    subtitle: o.subtitle,
    classification: CLASSIFICATION[o.classification],
    meta,
    summary: o.summary,
    sections,
    generatedAt: new Date(),
    options: o,
  };
}

export const ADDRESS_COLUMN_KEYS = Object.keys(ADDRESS_COLUMNS) as Array<keyof typeof ADDRESS_COLUMNS>;
