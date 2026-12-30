import { isAddressNode } from '../graph/entityView';
import type { CaseComment, CaseInfo, LogEntry } from '../api/cases';
import { RU } from '../i18n/ru';
import { STATUS_TITLE, actionTitle, logDetails, type LogValue } from '../lib/caseLog';
import { isUserLabelSource } from '../api/account';
import { edgeEndpoints, edgeFlavor, edgeTransfer, type EdgeFlavor } from '../api/edges';
import { KIND_TITLE, RELATION_TITLE, type EntityLink, type Fact, type Field, type GraphEntity } from '../api/registry';
import type { Quote } from '../api/valuations';
import type { AddressLabel, ChainInfo, GraphEdge, TaintAsset, TraceRisk } from '../api/types';
import { taintAssetKey, type GraphModel, type GraphNode } from '../graph/model';
import { displayAddress } from '../lib/chain';
import { crossingNetwork } from '../lib/crossChain';
import { GAP_TEXT, sourceTitle, type FiatEntry } from '../lib/fiat';
import type { GraphGroup } from '../lib/groups';
import { METHOD_TITLE, RISK_TITLE, categoryTitle, directionTitle, percent, shareBps } from '../lib/risk';
import { ADDRESS_COLUMNS, ENTITY_FIELDS, FIAT_COLUMNS, TRANSFER_COLUMNS, type ReportOptions } from './options';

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

export interface ReportFiat {
  currency: string;
  customRate: string;
  at: number;
  of: (edge: GraphEdge) => FiatEntry | null;
  today: ((edge: GraphEdge) => FiatEntry | null) | null;
}

export interface ReportCase {
  info: CaseInfo;
  comments: CaseComment[];
  log: LogEntry[];
  logCut: boolean;
}

export interface ReportInput {
  case: ReportCase | null;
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
  risk: TraceRisk | null;
  fiat: ReportFiat | null;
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
  decimals: number | null;
  amount: bigint | null;
  edge: GraphEdge;
}

interface Worth {
  total: bigint;
  valued: number;
  left: number;
}

const NOTHING: Worth = { total: 0n, valued: 0, left: 0 };

function addWorth(sum: Worth, entry: FiatEntry | null): Worth {
  if (entry?.state !== 'valued' || entry.low) return { ...sum, left: sum.left + 1 };
  return { ...sum, total: sum.total + entry.value, valued: sum.valued + 1 };
}

interface Sum {
  symbol: string;
  decimals: number | null;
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

export function exactUnits(raw: bigint, decimals: number | null, precision: number, thousands: boolean): string {
  if (decimals === null) return `${raw} base units`;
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

export function parseUnits(text: string, decimals: number | null): bigint | null {
  if (decimals === null) return null;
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
  const amount = (raw: bigint, decimals: number | null) => exactUnits(raw, decimals, o.precision, o.thousands);
  const sums = (flows: Iterable<Sum>) => [...flows]
    .filter((flow) => flow.amount !== 0n || flow.count > 0)
    .map((flow) => `${amount(flow.amount, flow.decimals)} ${flow.symbol}`)
    .join('; ');
  const assetMeta = new Map(model.stats.assets.map((asset) => [asset.key, asset] as const));
  const labelText = (label: AddressLabel) => (label.warning ? `! ${label.value}` : label.value);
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
  const label = (node: GraphNode) => labelsOf(node).find((item) => !item.warning)?.value ?? entityName(node.id) ?? '';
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
        block: tx.chain_block ?? tx.block_number,
        time: tx.timestamp,
        ok: tx.succeeded,
        flavor,
        from,
        to,
        asset: moved?.key ?? null,
        symbol: moved?.symbol ?? '',
        decimals: moved ? moved.decimals : 0,
        amount: moved?.amount ?? null,
        edge: tx,
      });
    }
  }
  const passes = (transfer: Transfer) => {
    if (!transfer.ok && !o.includeFailed) return false;
    if (transfer.flavor === 'protocol') return false;
    if (transfer.flavor === 'swap' && !o.includeSwaps) return false;
    if (['call', 'approval', 'wrap', 'system'].includes(transfer.flavor) && !o.includeCalls) return false;
    if (transfer.flavor === 'deployment' && !o.includeDeployments) return false;
    if (o.assetFilter === 'native' && transfer.flavor !== 'native') return false;
    if (o.assetFilter === 'tokens' && transfer.flavor !== 'token' && transfer.flavor !== 'crossing') return false;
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

  const fiat = o.fiat ? input.fiat : null;
  const money = (raw: bigint) => exactUnits(raw, 6, 2, o.thousands);
  const worth = (key: string, sum: Worth) => ({
    [key]: sum.valued > 0 ? money(sum.total) : sum.left > 0 ? '—' : '',
    [`raw:${key}`]: sum.valued > 0 ? exactUnits(sum.total, 6, 6, false) : null,
  });
  const valueColumn = (key: string, title: string): Array<[string, string, boolean?]> => (fiat ? [[key, `${title}, ${fiat.currency}`, true]] : []);
  const leftColumn: Array<[string, string, boolean?]> = fiat ? [['left', 'Transfers not in the value', true]] : [];

  const quoted = (transfer: Transfer): Record<string, unknown> => {
    const entry = fiat?.of(transfer.edge) ?? null;
    if (!fiat || !entry || entry.state === 'pending') return {};
    if (entry.state === 'gap') return { valueNote: GAP_TEXT[entry.gap] ?? entry.gap };
    const { quote } = entry;
    const today = fiat.today?.(transfer.edge) ?? null;
    return {
      value: money(entry.value),
      'raw:value': exactUnits(entry.value, 6, 6, false),
      valueToday: today?.state === 'valued' && !today.low ? money(today.value) : '',
      'raw:valueToday': today?.state === 'valued' && !today.low ? exactUnits(today.value, 6, 6, false) : null,
      priceUsd: quote?.price_usd ?? '',
      rateUsd: quote?.rate_per_usd ?? '',
      quoteSource: quote
        ? `${sourceTitle(quote.price_source)} ${new Date(quote.priced_at * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC; ${sourceTitle(quote.rate_source)} ${new Date(quote.rate_published_at * 1000).toISOString().slice(0, 10)}`
        : '',
      valueNote: entry.low ? 'low confidence, not in totals' : '',
    };
  };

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
    const flows = new Map<string, { symbol: string; decimals: number | null; inflow: bigint; outflow: bigint; internal: bigint; count: number; worthIn: Worth; worthOut: Worth; worthInside: Worth }>();
    for (const transfer of valued) {
      const key = transfer.asset as string;
      const flow = flows.get(key) ?? { symbol: transfer.symbol, decimals: transfer.decimals, inflow: 0n, outflow: 0n, internal: 0n, count: 0, worthIn: NOTHING, worthOut: NOTHING, worthInside: NOTHING };
      const amountOf = transfer.amount as bigint;
      const fromIn = inSet.has(transfer.from);
      const toIn = inSet.has(transfer.to);
      const entry = fiat?.of(transfer.edge) ?? null;
      if (fromIn && toIn) {
        flow.internal += amountOf;
        flow.worthInside = addWorth(flow.worthInside, entry);
      } else if (toIn) {
        flow.inflow += amountOf;
        flow.worthIn = addWorth(flow.worthIn, entry);
      } else {
        flow.outflow += amountOf;
        flow.worthOut = addWorth(flow.worthOut, entry);
      }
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
      ...worth('valueIn', flow.worthIn),
      ...worth('valueOut', flow.worthOut),
      ...worth('valueInside', flow.worthInside),
      left: flow.worthIn.left + flow.worthOut.left + flow.worthInside.left,
    }));
    sections.push({
      id: 'totals',
      title: 'Totals per asset',
      level: 1,
      blocks: [{
        kind: 'table',
        table: table('totals', 'Totals per asset', [['asset', 'Asset'], ['contract', 'Asset id'], ['count', 'Transfers', true], ['inflow', 'Into the set', true], ['outflow', 'Out of the set', true], ['internal', 'Within the set', true], ...valueColumn('valueIn', 'Value in'), ...valueColumn('valueOut', 'Value out'), ...valueColumn('valueInside', 'Value within'), ...leftColumn], rows,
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
        labels: labelsOf(node).map(labelText).join('; '),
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
        blocks: node.firstBlock && isAddressNode(node.id) ? `${node.firstBlock} – ${node.lastBlock}` : '',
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

  if (o.loss) {
    const outside = touching.filter((transfer) => transfer.amount !== null && transfer.asset !== null && transfer.ok && inSet.has(transfer.from) !== inSet.has(transfer.to));
    const paidAt = new Map<string, number>();
    for (const transfer of outside) {
      if (inSet.has(transfer.from)) paidAt.set(transfer.to, Math.min(paidAt.get(transfer.to) ?? Infinity, transfer.time));
    }
    const perAsset = new Map<string, { symbol: string; decimals: number | null; sent: bigint; back: bigint; worthSent: Worth; worthBack: Worth; todaySent: Worth; todayBack: Worth }>();
    const perAddress = new Map<string, { sent: Worth; back: Worth; out: number; returned: number }>();
    for (const transfer of outside) {
      const leaving = inSet.has(transfer.from);
      if (!leaving && transfer.time < (paidAt.get(transfer.from) ?? Infinity)) continue;
      const victim = leaving ? transfer.from : transfer.to;
      const asset = perAsset.get(transfer.asset as string) ?? { symbol: transfer.symbol, decimals: transfer.decimals, sent: 0n, back: 0n, worthSent: NOTHING, worthBack: NOTHING, todaySent: NOTHING, todayBack: NOTHING };
      const person = perAddress.get(victim) ?? { sent: NOTHING, back: NOTHING, out: 0, returned: 0 };
      const entry = fiat?.of(transfer.edge) ?? null;
      const today = fiat?.today?.(transfer.edge) ?? null;
      if (leaving) {
        asset.sent += transfer.amount as bigint;
        asset.worthSent = addWorth(asset.worthSent, entry);
        asset.todaySent = addWorth(asset.todaySent, today);
        person.sent = addWorth(person.sent, entry);
        person.out += 1;
      } else {
        asset.back += transfer.amount as bigint;
        asset.worthBack = addWorth(asset.worthBack, entry);
        asset.todayBack = addWorth(asset.todayBack, today);
        person.back = addWorth(person.back, entry);
        person.returned += 1;
      }
      perAsset.set(transfer.asset as string, asset);
      perAddress.set(victim, person);
    }
    const minus = (sent: Worth, back: Worth): Worth => ({ total: sent.total - back.total, valued: sent.valued + back.valued, left: sent.left + back.left });
    const plus = (a: Worth, b: Worth): Worth => ({ total: a.total + b.total, valued: a.valued + b.valued, left: a.left + b.left });
    if (perAsset.size > 0) {
      const blocks: Block[] = [{ kind: 'text', text: 'The chosen addresses are treated as the victims. Counted: what left them for outside addresses, less what those same recipients sent back afterwards. Transfers between the chosen addresses are not counted, so nothing is counted twice. Payments for goods, exchange deposits and swaps look the same on chain: check the list before calling the result a loss.' }];
      const flows = [...perAsset.values()];
      if (fiat) {
        const net = flows.reduce((sum, flow) => plus(sum, minus(flow.worthSent, flow.worthBack)), NOTHING);
        const today = flows.reduce((sum, flow) => plus(sum, minus(flow.todaySent, flow.todayBack)), NOTHING);
        const rows: Array<[string, string]> = [['Net outflow at the time of the transactions', net.valued > 0 ? `${money(net.total)} ${fiat.currency}` : '—']];
        if (fiat.today) rows.push(['Net outflow at today\'s price', today.valued > 0 ? `${money(today.total)} ${fiat.currency}` : '—']);
        rows.push(['Transfers not in the value', String(net.left)]);
        blocks.push({ kind: 'kv', rows });
      }
      blocks.push({
        kind: 'table',
        table: table('loss', 'Net outflow per asset', [['asset', 'Asset'], ['sent', 'Sent outside', true], ['back', 'Returned by recipients', true], ['net', 'Net', true], ...valueColumn('value', 'Net value'), ...(fiat?.today ? valueColumn('valueToday', 'Net value at today\'s price') : []), ...leftColumn], flows.map((flow) => ({
          asset: flow.symbol,
          sent: amount(flow.sent, flow.decimals),
          'raw:sent': flow.sent.toString(),
          back: amount(flow.back, flow.decimals),
          'raw:back': flow.back.toString(),
          net: amount(flow.sent - flow.back, flow.decimals),
          'raw:net': (flow.sent - flow.back).toString(),
          ...worth('value', minus(flow.worthSent, flow.worthBack)),
          ...worth('valueToday', minus(flow.todaySent, flow.todayBack)),
          left: flow.worthSent.left + flow.worthBack.left,
        }))),
      });
      blocks.push({
        kind: 'table',
        table: table('loss_addresses', 'Net outflow per address', [['address', 'Address'], ['out', 'Transfers out', true], ['returned', 'Transfers back', true], ...valueColumn('valueOut', 'Value out'), ...valueColumn('valueIn', 'Value back'), ...valueColumn('value', 'Net value'), ...leftColumn], [...perAddress.entries()].map(([id, person]) => ({
          address: addr(id),
          'raw:address': id,
          out: person.out,
          returned: person.returned,
          ...worth('valueOut', person.sent),
          ...worth('valueIn', person.back),
          ...worth('value', minus(person.sent, person.back)),
          left: person.sent.left + person.back.left,
        }))),
      });
      sections.push({ id: 'loss', title: 'Loss estimate', level: 1, blocks });
    }
  }

  if (o.byEntity) {
    const per = new Map<string, { name: string; addresses: Set<string>; received: Map<string, Sum>; sent: Map<string, Sum>; count: number; worthIn: Worth; worthOut: Worth }>();
    for (const node of chosen) {
      const who = owner.get(node.id);
      if (!who || (o.entityIds !== null && !o.entityIds.includes(who.id))) continue;
      const item = per.get(who.id) ?? { name: who.name, addresses: new Set(), received: new Map(), sent: new Map(), count: 0, worthIn: NOTHING, worthOut: NOTHING };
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
      const entry = fiat?.of(transfer.edge) ?? null;
      if (sender) { add(sender.sent); sender.count += 1; sender.worthOut = addWorth(sender.worthOut, entry); }
      if (receiver) { add(receiver.received); receiver.count += 1; receiver.worthIn = addWorth(receiver.worthIn, entry); }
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
          ...worth('valueIn', item.worthIn),
          ...worth('valueOut', item.worthOut),
          left: item.worthIn.left + item.worthOut.left,
        };
      });
      sections.push({
        id: 'by-entity',
        title: 'Aggregated by entity',
        level: 1,
        blocks: [{ kind: 'table', table: table('by_entity', 'Aggregated by entity', [['entity', 'Entity'], ['kind', 'Kind'], ['risk', 'Risk'], ['addresses', 'Addresses', true], ['transfers', 'Transfers', true], ['received', 'Received'], ['sent', 'Sent'], ...valueColumn('valueIn', 'Value in'), ...valueColumn('valueOut', 'Value out'), ...leftColumn], rows, 'Transfers inside one entity are left out.') }],
      });
    }
  }

  if (o.entityFlows) {
    const flows = new Map<string, { from: string; to: string; symbol: string; decimals: number | null; amount: bigint; count: number; first: number; last: number }>();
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
          label: node ? labelsOf(node).map(labelText).join('; ') : '',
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
    const buckets = new Map<string, { period: string; symbol: string; decimals: number | null; amount: bigint; count: number }>();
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

  const crossed = touching.flatMap((transfer) => (transfer.edge.kind === 'crossing' ? [{ transfer, link: transfer.edge.crossing }] : []));
  if (crossed.length > 0) {
    const rows = crossed.map(({ transfer, link }) => ({
      time: time(transfer.time),
      bridge: link.name,
      direction: link.side === 'departure' ? 'Went to another network' : 'Came from another network',
      network: crossingNetwork(link) ?? 'Unknown',
      amount: transfer.amount === null ? '' : `${exactUnits(transfer.amount, transfer.decimals ?? 0, transfer.decimals ?? 0, o.thousands)} ${transfer.symbol}`.trim(),
      recipient: link.side === 'departure' ? link.recipient ?? link.far?.party ?? '' : link.far?.party ?? '',
      state: link.far ? 'Found by the order number' : 'Not linked, the trace stops here',
      order: link.id,
      hash: transfer.hash,
      other: link.far?.tx_hash ?? '',
    }));
    sections.push({
      id: 'crossings',
      title: 'Transfers between networks',
      level: 1,
      blocks: [{
        kind: 'table',
        table: table(
          'crossings',
          'Transfers between networks',
          [['time', 'Time'], ['bridge', 'Bridge'], ['direction', 'Direction'], ['network', 'Other network'], ['amount', 'Amount', true], ['recipient', 'Address on the other side'], ['state', 'Other side'], ['order', 'Order number'], ['hash', 'Transaction'], ['other', 'Transaction on the other side']],
          rows,
          'Both sides are joined only by the order number of the bridge.',
        ),
      }],
    });
  }

  if (o.transfers === 'aggregated' || o.transfers === 'both') {
    const pairs = new Map<string, { from: string; to: string; symbol: string; decimals: number | null; amount: bigint; count: number; first: number; last: number; worth: Worth }>();
    for (const transfer of valued) {
      const key = `${transfer.from}|${transfer.to}|${transfer.asset}`;
      const pair = pairs.get(key) ?? { from: transfer.from, to: transfer.to, symbol: transfer.symbol, decimals: transfer.decimals, amount: 0n, count: 0, first: Infinity, last: 0, worth: NOTHING };
      pair.amount += transfer.amount as bigint;
      pair.worth = addWorth(pair.worth, fiat?.of(transfer.edge) ?? null);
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
      ...worth('value', pair.worth),
      left: pair.worth.left,
      count: pair.count,
      period: `${time(pair.first)} – ${time(pair.last)}`,
    }));
    if (rows.length > 0) {
      sections.push({
        id: 'pairs',
        title: 'Transfers aggregated per pair',
        level: 1,
        blocks: [{ kind: 'table', table: table('pairs', 'Transfers per pair', [['from', 'From'], ['fromEntity', 'From entity'], ['to', 'To'], ['toEntity', 'To entity'], ['asset', 'Asset'], ['amount', 'Amount', true], ...valueColumn('value', 'Estimated value'), ['count', 'Transfers', true], ...leftColumn, ['period', 'Period']], rows) }],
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
      .filter((key) => cols[key] && (!FIAT_COLUMNS.has(key) || (fiat !== null && (key !== 'valueToday' || fiat.today !== null))))
      .map((key) => [
        key,
        key === 'value' || key === 'valueToday' || key === 'rateUsd' ? `${TRANSFER_COLUMNS[key]}, ${fiat?.currency}` : TRANSFER_COLUMNS[key],
        ['amount', 'block', 'value', 'valueToday', 'priceUsd', 'rateUsd'].includes(key),
      ]);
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
      ...quoted(transfer),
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
      label: labelText(item),
      source: item.source,
      kind: item.warning ? 'warning' : isUserLabelSource(item.source) ? 'analyst' : 'provider',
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
          return `${amount(raw, meta?.decimals ?? null)} ${meta?.symbol ?? key}`;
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
    const risk = input.risk;
    if (risk && risk.exposures.length > 0) {
      const units = (asset: TaintAsset, raw: string) => {
        const key = taintAssetKey(asset);
        const meta = assetMeta.get(key);
        return `${amount(BigInt(raw), meta?.decimals ?? null)} ${meta?.symbol ?? key}`;
      };
      const blocks: Block[] = [{
        kind: 'kv',
        rows: [
          ['Traced addresses', risk.seeds.map(addr).join(', ')],
          ['Counting method', METHOD_TITLE[risk.method]],
          ['Risk rules', `${risk.rule_set.name} v${risk.rule_set.version}`],
        ],
      }];
      if (risk.unopened.length > 0) blocks.push({ kind: 'text', text: 'The balances before the block range are not known for some addresses, so the shares are an upper limit.' });
      if (risk.gapped) blocks.push({ kind: 'text', text: 'The block range has gaps, so the shares may be off.' });
      blocks.push(risk.verdicts.length > 0
        ? {
          kind: 'table',
          table: table('verdicts', 'Risk findings', [['finding', 'Finding'], ['risk', 'Risk'], ['direction', 'Direction'], ['amount', 'Amount', true], ['share', 'Share', true], ['hops', 'Nearest, hops', true], ['grounds', 'Sources']], risk.verdicts.map((verdict) => ({
            finding: verdict.title,
            risk: RISK_TITLE[verdict.risk],
            direction: directionTitle(verdict.direction),
            amount: units(verdict.asset, verdict.amount),
            share: percent(verdict.share_bps),
            hops: verdict.nearest ?? '',
            grounds: [...new Set(verdict.grounds.map((mark) => `${mark.source.kind}:${mark.source.name}`))].join('; '),
          }))),
        }
        : { kind: 'text', text: 'No rule fired. This covers only the traced part and does not mean the funds are clean.' });
      const shares = risk.exposures.flatMap((exposure) => [
        ...exposure.categories.map((share) => ({
          direction: directionTitle(exposure.direction),
          category: categoryTitle(share.category),
          share: percent(share.share_bps),
          amount: units(exposure.asset, share.amount),
          direct: units(exposure.asset, share.direct),
          hops: share.nearest ?? '',
        })),
        ...(BigInt(exposure.unattributed) > 0n ? [{
          direction: directionTitle(exposure.direction),
          category: 'Not traced',
          share: percent(shareBps(exposure.unattributed, exposure.total)),
          amount: units(exposure.asset, exposure.unattributed),
          direct: '',
          hops: '',
        }] : []),
      ]);
      blocks.push({ kind: 'table', table: table('exposure', 'Exposure by category', [['direction', 'Direction'], ['category', 'Category'], ['share', 'Share', true], ['amount', 'Amount', true], ['direct', 'Of it directly', true], ['hops', 'Nearest, hops', true]], shares) });
      sections.push({ id: 'exposure', title: 'Risk and exposure', level: 1, blocks });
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
    const sourcesOf = (pick: (quote: Quote) => string) => [...new Set(touching.flatMap((transfer) => {
      const entry = fiat?.of(transfer.edge);
      return entry?.state === 'valued' && entry.quote ? [sourceTitle(pick(entry.quote))] : [];
    }))].sort().join(', ') || 'none';
    const sources = [...new Set(chosen.flatMap((node) => labelsOf(node).map((item) => item.source)))].sort();
    const heuristics = [...new Set(chosen.flatMap((node) => node.tags.map((tag) => `${tag.source.name} v${tag.source.version}`)))].sort();
    sections.push({
      id: 'method',
      title: 'Method and sources',
      level: 1,
      blocks: [
        { kind: 'text', text: `Transactions come from ${input.chain?.name ?? 'the chain'} blocks ${input.span.from}–${input.span.to} as loaded on the canvas. Amounts are exact on-chain values in each asset's own units, rounded to ${o.precision < 0 ? 'full precision' : `${o.precision} decimals`} for display. Times are ${o.timezone === 'utc' ? 'in UTC' : 'in the viewer\'s local time zone'}.` },
        ...(fiat ? [
          { kind: 'text' as const, text: `Values in ${fiat.currency} are estimates: the amount times the market price in USD closest to the transaction, times the exchange rate of that day; on days without a published rate the last earlier one is used. Prices are aggregated from exchanges and may differ from the price of a particular deal. Transfers without a price or with a low-confidence price are counted separately and are not in the totals.` },
          { kind: 'kv' as const, rows: [
            ['Price sources', sourcesOf((quote) => quote.price_source)],
            ['Rate sources', sourcesOf((quote) => quote.rate_source)],
            ...(fiat.customRate ? [['Rate set by the author', `1 USD = ${fiat.customRate} ${fiat.currency}`] as [string, string]] : []),
            ['Values fixed at', time(fiat.at)],
          ] as Array<[string, string]> },
        ] : []),
        { kind: 'text', text: 'Entity attribution comes from the registry: direct attributions, cluster attributions and propagation along clusters. Each attribution and fact carries its own method, source and confidence.' },
        { kind: 'kv', rows: [['Label sources', sources.join(', ') || 'none'], ['Heuristics', heuristics.join(', ') || 'none'], ['Sensitive data', o.sensitive ? 'included' : 'left out (sensitive and unregistered facts, evidence behind attributions and facts)']] },
      ],
    });
  }

  if (input.case && (o.caseInfo || o.caseLog)) {
    const { info, comments, log, logCut } = input.case;
    const seconds = (iso: string) => Math.floor(Date.parse(iso) / 1000);
    const blocks: Block[] = [];
    if (o.caseInfo) {
      const rows: Array<[string, string]> = [['Case', `#${info.number} ${info.title}`], ['Case status', STATUS_TITLE[info.status]]];
      if (info.assignee_name) rows.push(['Responsible', info.assignee_name]);
      if (info.due_on) rows.push(['Due date', info.due_on]);
      if (info.description) rows.push(['Description', info.description]);
      if (info.resolution) rows.push(['Outcome', info.resolution]);
      blocks.push({ kind: 'kv', rows });
      const open = comments.filter((comment) => comment.check === 'open').reverse();
      if (open.length === 0) blocks.push({ kind: 'text', text: 'No unresolved questions.' });
      else {
        blocks.push({ kind: 'table', table: table('case-questions', 'Unresolved questions', [['at', 'Time'], ['author', 'Author'], ['about', 'About'], ['question', 'Question']], open.map((comment) => ({
          at: time(seconds(comment.created_at)),
          author: comment.author_name,
          about: comment.address ? addr(comment.address.toLowerCase()) : comment.tx_hash ?? '',
          question: comment.body,
        }))) });
      }
    }
    if (o.caseLog) {
      const ru = o.language === 'ru';
      const word = (text: string) => (ru ? RU[text] ?? text : text);
      const value = (item: LogValue | null) => (item ? (item.word ? word(item.text) : item.text) : '—');
      blocks.push({ kind: 'table', table: table('case-log', 'Case activity log', [['at', 'Time'], ['who', 'Who'], ['what', 'Action'], ['subject', 'Subject'], ['details', 'Details']], [...log].reverse().map((entry) => ({
        at: time(seconds(entry.at)),
        who: entry.via === 'session' ? entry.actor_name : `${entry.actor_name} (${word(entry.via === 'agent' ? 'AI agent' : 'API key')}${entry.via_name ? `: ${entry.via_name}` : ''})`,
        what: word(actionTitle(entry.action)),
        subject: entry.title ?? '',
        details: logDetails(entry).map((detail) => `${word(detail.field)}: ${entry.details.changes ? `${value(detail.before)} → ` : ''}${value(detail.after)}`).join('; '),
      })), logCut ? 'Only the latest entries of the log are here.' : undefined) });
    }
    sections.unshift({ id: 'case', title: 'Case', level: 1, blocks });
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
