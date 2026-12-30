import { ROLES, type AddressRole, type ExchangeAddress } from '../api/registry';
import type { ChainInfo } from '../api/types';

const COLUMNS = ['address', 'chain', 'exchange', 'role', 'source'] as const;
type Column = (typeof COLUMNS)[number];

const HEADERS: Record<string, Column> = {
  address: 'address',
  wallet: 'address',
  адрес: 'address',
  chain: 'chain',
  network: 'chain',
  сеть: 'chain',
  exchange: 'exchange',
  биржа: 'exchange',
  role: 'role',
  type: 'role',
  роль: 'role',
  source: 'source',
  link: 'source',
  источник: 'source',
};

const ROLE_WORDS: Record<string, AddressRole> = {
  hot: 'hot_wallet',
  cold: 'cold_wallet',
  депозит: 'deposit',
  горячий: 'hot_wallet',
  'горячий кошелёк': 'hot_wallet',
  холодный: 'cold_wallet',
  'холодный кошелёк': 'cold_wallet',
  неизвестно: 'unknown',
};

export interface ListDefaults {
  exchange: string;
  chain: number;
  role: AddressRole | '';
  source: string;
}

export interface ListProblem {
  line: number;
  text: string;
}

export interface ExchangeGroup {
  exchange: string;
  addresses: ExchangeAddress[];
}

export interface ExchangeList {
  groups: ExchangeGroup[];
  total: number;
  problems: ListProblem[];
}

function cellsOf(line: string, delimiter: string): string[] {
  const cells: string[] = [];
  let cell = '';
  let quoted = false;
  for (let index = 0; index < line.length; index += 1) {
    const char = line[index];
    if (quoted) {
      if (char !== '"') cell += char;
      else if (line[index + 1] === '"') {
        cell += '"';
        index += 1;
      } else quoted = false;
    } else if (char === '"' && cell.trim() === '') {
      cell = '';
      quoted = true;
    } else if (char === delimiter) {
      cells.push(cell.trim());
      cell = '';
    } else cell += char;
  }
  cells.push(cell.trim());
  return cells;
}

function delimiterOf(line: string): string {
  return ['\t', ';', ','].map((char) => ({ char, at: line.indexOf(char) }))
    .filter((item) => item.at >= 0)
    .sort((left, right) => left.at - right.at)[0]?.char ?? ',';
}

function looksLikeAddress(cell: string): boolean {
  return /^(0x)?[0-9a-f]{40,42}$/i.test(cell) || /^T[0-9A-Za-z]{33}$/.test(cell);
}

function chainOf(cell: string, chains: ChainInfo[]): number | null {
  if (/^\d+$/.test(cell)) return chains.find((chain) => chain.chain_id === Number(cell))?.chain_id ?? null;
  const name = cell.toLowerCase();
  const exact = chains.find((chain) => chain.name.toLowerCase() === name);
  if (exact) return exact.chain_id;
  const close = chains.filter((chain) => chain.name.toLowerCase().split(/\s+/)[0] === name);
  return close.length === 1 ? close[0].chain_id : null;
}

function roleOf(cell: string): AddressRole | null {
  const word = cell.toLowerCase().replace(/[\s_-]+/g, ' ');
  const known = ROLES.find((role) => role.replace(/_/g, ' ') === word);
  return known ?? ROLE_WORDS[word] ?? null;
}

export function parseExchangeList(text: string, defaults: ListDefaults, chains: ChainInfo[]): ExchangeList {
  const groups = new Map<string, ExchangeGroup>();
  const problems: ListProblem[] = [];
  let columns: Array<Column | null> | null = null;
  let headerDelimiter: string | null = null;
  let started = false;
  let total = 0;

  const add = (line: number, row: Partial<Record<Column, string>>) => {
    const refuse = (reason: string) => problems.push({ line, text: reason });
    const address = row.address?.trim() ?? '';
    if (!address) return refuse('no address');
    const chain = row.chain ? chainOf(row.chain, chains) : defaults.chain;
    if (chain === null) return refuse(`unknown chain ${row.chain}`);
    const role = row.role ? roleOf(row.role) : defaults.role;
    if (role === null) return refuse(`unknown role ${row.role}`);
    if (role === '') return refuse('no role');
    const exchange = (row.exchange || defaults.exchange).trim();
    if (!exchange) return refuse('no exchange');
    const source = (row.source || defaults.source).trim();
    if (!source) return refuse('no source');
    const key = exchange.toLowerCase();
    const group = groups.get(key) ?? { exchange, addresses: [] };
    group.addresses.push({ chain, address, role, source });
    groups.set(key, group);
    total += 1;
  };

  text.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim();
    if (!line) return;
    const delimiter = headerDelimiter ?? delimiterOf(line);
    const cells = cellsOf(line, delimiter);
    if (!started) {
      started = true;
      const named = cells.map((cell) => HEADERS[cell.toLowerCase()] ?? null);
      if (named.includes('address')) {
        columns = named;
        headerDelimiter = delimiter;
        return;
      }
    }
    if (columns) {
      const row: Partial<Record<Column, string>> = {};
      columns.forEach((column, at) => {
        if (column && cells[at]) row[column] = cells[at];
      });
      add(index + 1, row);
      return;
    }
    const words = line.split(/[\s,;]+/).filter(Boolean);
    if (words.every(looksLikeAddress)) {
      for (const address of words) add(index + 1, { address });
      return;
    }
    const [address, chain, exchange, role, ...source] = cells;
    add(index + 1, { address, chain, exchange, role, source: source.join(delimiter) });
  });

  return { groups: [...groups.values()], total, problems };
}
