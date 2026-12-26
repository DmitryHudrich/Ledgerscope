export type ReportFormat = 'pdf' | 'html' | 'markdown' | 'csv' | 'json';
export type Classification = 'none' | 'confidential' | 'restricted';
export type AddressScope = 'all' | 'selected' | 'selectedNeighbors' | 'entities' | 'roots' | 'attributed' | 'unattributed' | 'labeled' | 'custom';
export type AddressSort = 'volume' | 'txs' | 'first' | 'last' | 'label' | 'address';
export type TransferMode = 'none' | 'aggregated' | 'detailed' | 'both';
export type TransferScope = 'between' | 'touching';
export type AssetFilter = 'all' | 'native' | 'tokens';
export type TransferSort = 'time' | 'timeDesc' | 'amount';
export type TimeBucket = 'none' | 'day' | 'week' | 'month';
export type EntityScope = 'ofAddresses' | 'all';
export type LabelSources = 'all' | 'user' | 'system';

export const ADDRESS_COLUMNS = {
  labels: 'Labels',
  entity: 'Entity',
  role: 'Role in entity',
  kind: 'Kind (contract / wallet)',
  depth: 'Depth from roots',
  root: 'Root marker',
  txIn: 'Incoming tx count',
  txOut: 'Outgoing tx count',
  received: 'Received per asset',
  sent: 'Sent per asset',
  net: 'Net flow per asset',
  counterparties: 'Counterparty count',
  firstSeen: 'First seen',
  lastSeen: 'Last seen',
  blocks: 'Block range',
  tags: 'Heuristic tags',
  taint: 'Taint role and amounts',
  groups: 'Canvas groups',
} as const;
export type AddressColumn = keyof typeof ADDRESS_COLUMNS;

export const TRANSFER_COLUMNS = {
  time: 'Time',
  block: 'Block',
  hash: 'Tx hash',
  from: 'From',
  fromEntity: 'From entity',
  to: 'To',
  toEntity: 'To entity',
  asset: 'Asset',
  amount: 'Amount',
  type: 'Type',
  status: 'Status',
  value: 'Estimated value',
  valueToday: 'Value at today\'s price',
  priceUsd: 'Price, USD',
  rateUsd: 'Rate per USD',
  quoteSource: 'Price and rate sources',
  valueNote: 'Estimate note',
} as const;
export type TransferColumn = keyof typeof TRANSFER_COLUMNS;

export const ENTITY_FIELDS = {
  kind: 'Kind',
  categories: 'Categories',
  risk: 'Risk',
  scope: 'Visibility scope',
  sharedWith: 'Shared with teams',
  aliases: 'Aliases',
  parent: 'Parent entity',
  jurisdiction: 'Jurisdiction',
  website: 'Website',
  description: 'Description',
  members: 'Member addresses',
  memberRole: 'Member role and path',
  memberProvenance: 'Attribution provenance',
} as const;
export type EntityField = keyof typeof ENTITY_FIELDS;

export const FIAT_COLUMNS: ReadonlySet<TransferColumn> = new Set<TransferColumn>(['value', 'valueToday', 'priceUsd', 'rateUsd', 'quoteSource', 'valueNote']);

export interface ReportOptions {
  format: ReportFormat;
  language: 'en' | 'ru';
  title: string;
  subtitle: string;
  author: string;
  caseRef: string;
  classification: Classification;
  summary: string;
  pageSize: 'A4' | 'Letter' | 'Legal';
  orientation: 'portrait' | 'landscape';
  fontSize: 'small' | 'normal' | 'large';
  cover: boolean;
  toc: boolean;
  snapshot: boolean;
  methodology: boolean;
  caseInfo: boolean;
  caseLog: boolean;
  stats: boolean;
  timezone: 'utc' | 'local';
  addressStyle: 'full' | 'short';
  precision: number;
  thousands: boolean;
  sensitive: boolean;

  fiat: boolean;
  fiatCurrency: string;
  fiatToday: boolean;
  loss: boolean;

  addressScope: AddressScope;
  customAddresses: string;
  includeContracts: boolean;
  includeWallets: boolean;
  minTxCount: number;
  sortAddresses: AddressSort;
  maxAddresses: number;
  addressTable: boolean;
  addressColumns: Record<AddressColumn, boolean>;

  transfers: TransferMode;
  transferScope: TransferScope;
  assetFilter: AssetFilter;
  assetSymbols: string;
  includeFailed: boolean;
  includeSwaps: boolean;
  includeCalls: boolean;
  includeDeployments: boolean;
  dateFrom: string;
  dateTo: string;
  minAmount: string;
  maxTransfers: number;
  transferSort: TransferSort;
  transferColumns: Record<TransferColumn, boolean>;

  totals: boolean;
  byEntity: boolean;
  entityFlows: boolean;
  counterparties: boolean;
  topN: number;
  timeBuckets: TimeBucket;

  entities: boolean;
  entityScope: EntityScope;
  entityIds: string[] | null;
  entityFields: Record<EntityField, boolean>;
  facts: boolean;
  factKeys: string[] | null;
  factProvenance: boolean;
  relations: boolean;
  entityLinks: boolean;

  labels: boolean;
  labelSources: LabelSources;
  taint: boolean;
  groups: boolean;

  csvLayout: 'single' | 'separate';
  csvDelimiter: ',' | ';' | '\t';
  jsonRaw: boolean;
}

const all = <K extends string>(keys: Record<K, string>, on = true): Record<K, boolean> =>
  Object.fromEntries(Object.keys(keys).map((key) => [key, on])) as Record<K, boolean>;

export function defaultOptions(): ReportOptions {
  return {
    format: 'pdf',
    language: 'en',
    title: 'Investigation report',
    subtitle: '',
    author: '',
    caseRef: '',
    classification: 'none',
    summary: '',
    pageSize: 'A4',
    orientation: 'portrait',
    fontSize: 'normal',
    cover: true,
    toc: true,
    snapshot: true,
    methodology: true,
    caseInfo: true,
    caseLog: false,
    stats: true,
    timezone: 'utc',
    addressStyle: 'full',
    precision: 6,
    thousands: true,
    sensitive: false,

    fiat: true,
    fiatCurrency: '',
    fiatToday: false,
    loss: false,

    addressScope: 'all',
    customAddresses: '',
    includeContracts: true,
    includeWallets: true,
    minTxCount: 0,
    sortAddresses: 'volume',
    maxAddresses: 500,
    addressTable: true,
    addressColumns: { ...all(ADDRESS_COLUMNS), depth: false, root: false, blocks: false, groups: false },

    transfers: 'aggregated',
    transferScope: 'between',
    assetFilter: 'all',
    assetSymbols: '',
    includeFailed: false,
    includeSwaps: true,
    includeCalls: false,
    includeDeployments: false,
    dateFrom: '',
    dateTo: '',
    minAmount: '',
    maxTransfers: 2000,
    transferSort: 'time',
    transferColumns: { ...all(TRANSFER_COLUMNS), block: false },

    totals: true,
    byEntity: true,
    entityFlows: true,
    counterparties: true,
    topN: 15,
    timeBuckets: 'none',

    entities: true,
    entityScope: 'ofAddresses',
    entityIds: null,
    entityFields: { ...all(ENTITY_FIELDS), memberProvenance: false, scope: false },
    facts: true,
    factKeys: null,
    factProvenance: false,
    relations: true,
    entityLinks: true,

    labels: true,
    labelSources: 'all',
    taint: true,
    groups: false,

    csvLayout: 'separate',
    csvDelimiter: ',',
    jsonRaw: true,
  };
}

export interface ReportPreset {
  id: string;
  title: string;
  hint: string;
  apply: (options: ReportOptions) => ReportOptions;
}

export const PRESETS: ReportPreset[] = [
  {
    id: 'full',
    title: 'Full investigation',
    hint: 'Everything: addresses, entities with facts, aggregated and detailed transfers',
    apply: (options) => ({ ...options, transfers: 'both', entities: true, facts: true, relations: true, totals: true, byEntity: true, entityFlows: true, counterparties: true, labels: true, taint: true, groups: true, timeBuckets: 'day' }),
  },
  {
    id: 'summary',
    title: 'Executive summary',
    hint: 'Totals, entities and flows between them, no transaction lists',
    apply: (options) => ({ ...options, transfers: 'none', addressTable: true, maxAddresses: 50, sortAddresses: 'volume', facts: false, relations: true, counterparties: true, topN: 10, timeBuckets: 'none', addressColumns: { ...options.addressColumns, tags: false, taint: false, blocks: false, depth: false, groups: false } }),
  },
  {
    id: 'aml',
    title: 'Compliance / AML',
    hint: 'Entities, risk, categories, taint and counterparty exposure',
    apply: (options) => ({ ...options, entities: true, entityFields: { ...options.entityFields, risk: true, categories: true, members: true, memberProvenance: true }, factProvenance: true, relations: true, taint: true, counterparties: true, byEntity: true, entityFlows: true, transfers: 'aggregated', methodology: true }),
  },
  {
    id: 'ledger',
    title: 'Transfer ledger',
    hint: 'A detailed list of transfers between the chosen addresses',
    apply: (options) => ({ ...options, transfers: 'detailed', transferScope: 'between', entities: false, totals: true, byEntity: false, entityFlows: false, counterparties: false, labels: false, taint: false, snapshot: false, cover: false, toc: false, maxTransfers: 20000, transferColumns: { ...options.transferColumns, block: true } }),
  },
];

const STORE_KEY = 'ledgerscope.report.options';

export function loadOptions(): ReportOptions {
  const base = defaultOptions();
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (!raw) return base;
    const saved = JSON.parse(raw) as Partial<ReportOptions>;
    return {
      ...base,
      ...saved,
      sensitive: false,
      classification: saved.classification === 'confidential' || saved.classification === 'restricted' ? saved.classification : 'none',
      customAddresses: '',
      summary: '',
      entityIds: null,
      addressColumns: { ...base.addressColumns, ...saved.addressColumns },
      transferColumns: { ...base.transferColumns, ...saved.transferColumns },
      entityFields: { ...base.entityFields, ...saved.entityFields },
    };
  } catch {
    return base;
  }
}

export function saveOptions(options: ReportOptions): void {
  const { sensitive: _sensitive, customAddresses: _custom, summary: _summary, ...kept } = options;
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(kept));
  } catch {
    return;
  }
}
