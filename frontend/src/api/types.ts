export interface TxMeta {
  tx_hash: string;
  block_number: number;
  timestamp: number;
  succeeded: boolean;
  chain_id?: number;
  chain_block?: number;
}

export type ContractAction =
  | {
      kind: 'erc20_transfer';
      token: string;
      from: string;
      to: string;

      amount: string;
      token_name: string;
      decimals: number | null;
    }
  | {
      kind: 'swap';
      protocol: string;
      family: 'uniswap_v2' | 'uniswap_v3' | 'uniswap_v4';
      pool: string;
      pool_id: string | null;
      fee: number | null;
      token_in: string;
      symbol_in: string;
      decimals_in: number | null;
      amount_in: string;
      token_out: string;
      symbol_out: string;
      decimals_out: number | null;
      amount_out: string;
      source: { kind: TagSourceKind; name: string; version: number };
    }
  | {
      kind: 'approval';
      token: string;
      owner: string;
      spender: string;
      amount: string;
      unlimited: boolean;
      token_name: string;
      decimals: number | null;
    }
  | {
      kind: 'wrap' | 'unwrap';
      token: string;
      holder: string;
      amount: string;
      token_name: string;
      decimals: number | null;
      source: { kind: TagSourceKind; name: string; version: number };
    }
  | { kind: 'other'; method?: string | null; selector?: string | null };

export type Interaction =
  | { kind: 'protocol' }
  | {
      kind: 'native_transfer';
      from: string;
      to: string;

      amount: string;
      inner?: boolean;
      source?: { kind: TagSourceKind; name: string; version: number } | null;
    }
  | {
      kind: 'asset_transfer';
      asset_id: string;
      symbol: string;
      decimals: number;
      from: string;
      to: string;

      amount: string;
    }
  | {
      kind: 'system_action';
      action: string;
      from: string;
      to: string | null;

      amount: string;
    }
  | {
      kind: 'crossing';
      token: string | null;
      from: string;
      to: string;
      amount: string;
      symbol: string;
      decimals: number | null;
      crossing: CrossingLink;
    }
  | { kind: 'contract_deployment'; deployer: string; contract_address: string }
  | {
      kind: 'swap_leg';
      from: string;
      to: string;
      token: string;
      symbol: string;
      decimals: number | null;
      amount: string;
      swap: SettledSwap;
    }
  | {
      kind: 'contract_interaction';
      interactor: string;
      contract_address: string;
      action: ContractAction;
    };

export type GraphEdge = TxMeta & Interaction;

export type CrossingStatus = 'linked' | 'not_found' | 'chain_not_served' | 'unsearchable' | 'not_followed' | 'limit_reached' | 'failed';

export interface CrossingSide {
  chain_id: number;
  tx_hash: string;
  timestamp: number;
  contract: string;
  party: string | null;
  token: string | null;
  amount: string | null;
}

export interface CrossingLink {
  node: string;
  protocol: string;
  name: string;
  id: string;
  side: 'departure' | 'arrival';
  network: string | null;
  network_chain: number | null;
  recipient: string | null;
  status: CrossingStatus;
  near: CrossingSide;
  far: CrossingSide | null;
  source: { kind: TagSourceKind; name: string; version: number };
}

export interface BlockRangeSpan {
  from_block: number;
  to_block: number;
  block_count: number;
}

/** Read-only address identity attached by the backend label provider. */
export interface AddressLabel {
  value: string;
  source: string;
  warning?: boolean;
}

export interface GraphNode {
  address: string;
  labels: AddressLabel[];
  depth: number;
  root: boolean;
  expanded: boolean;
}

export type TagSourceKind = 'heuristic' | 'provider' | 'user' | 'agent';

export interface GraphTag {
  subject_kind: 'address' | 'tx';
  subject: string;
  key: string;
  category: string;
  confidence: number;
  source: { kind: TagSourceKind; name: string; version: number };
  evidence: string[];
  note: string;
}

export interface SwapParty {
  address: string;
  labels: AddressLabel[];
  contract: boolean;
}

export interface SettledSwap {
  tx_hash: string;
  block_number: number;
  timestamp: number;
  payer: SwapParty;
  token_in: string;
  symbol_in: string;
  decimals_in: number | null;
  amount_in: string;
  token_out: string;
  symbol_out: string;
  decimals_out: number | null;
  received: Array<{ recipient: SwapParty; amount: string }>;
  extras?: Array<{ recipient: SwapParty; token: string; symbol: string; decimals: number | null; amount: string }>;
  protocols: string[];
}

export interface GraphResponse {
  swaps?: SettledSwap[];
  nodes: GraphNode[];
  edges: GraphEdge[];
  tags?: GraphTag[];
  span: BlockRangeSpan;
  filled_from_rpc: BlockRangeSpan[];
  truncated: boolean;
  inner_unknown?: number;
  taint?: TaintInfo;
  crossings?: CrossingLink[];
}

export interface TaintAsset {
  chain_id?: number;
  kind: 'native' | 'token' | 'issued';
  id: string | null;
}

export interface TaintFlow {
  chain_id?: number;
  tx_hash: string;
  block_number: number;
  timestamp: number;
  slot: number;
  kind: 'value' | 'transfer' | 'issued' | 'payout' | 'wrap' | 'unwrap';
  asset: TaintAsset;
  from: string;
  to: string;
  amount: string;
  tainted: string;
  share_bps: number;
  source: { kind: TagSourceKind; name: string; version: number } | null;
  direction?: TraceDirectionFlow;
}

export type TraceDirectionFlow = 'forward' | 'backward';
export type TraceDirection = TraceDirectionFlow | 'both';

export interface TaintOrigin {
  address: string;
  asset: TaintAsset;
  amount: string;
  upstream: boolean;
}

export interface TaintReceived {
  asset: TaintAsset;
  amount: string;
}

export interface TaintHolding {
  address: string;
  asset: TaintAsset;
  total: string;
  tainted: string;
}

export interface TaintInfo {
  policy: string;
  direction?: TraceDirection;
  min_share_bps: number;
  seeds: string[];
  sinks: string[];
  transit: string[];
  flows: TaintFlow[];
  holdings: TaintHolding[];
  origins?: TaintOrigin[];
  received?: TaintReceived[];
  origins_considered?: number;
  risk?: TraceRisk;
}

export type RiskLevel = 'none' | 'low' | 'medium' | 'high' | 'severe';
export type TaintMethod = 'haircut' | 'fifo' | 'poison';

export interface RiskMark {
  category: string;
  name: string;
  risk: RiskLevel;
  confidence: number;
  source: { kind: TagSourceKind; name: string; version: number };
  note: string;
  since: number | null;
  until: number | null;
}

export interface AddressMarks {
  address: string;
  marks: RiskMark[];
}

export interface ExposureRow {
  address: string;
  standing: 'arrived' | 'held' | 'source' | 'opening';
  amount: string;
  share_bps: number;
  hops: number | null;
  first: number | null;
  last: number | null;
}

export interface CategoryShare {
  category: string;
  risk: RiskLevel;
  amount: string;
  share_bps: number;
  direct: string;
  nearest: number | null;
  addresses: number;
}

export interface Exposure {
  direction: TraceDirectionFlow;
  method: TaintMethod;
  asset: TaintAsset;
  total: string;
  unattributed: string;
  categories: CategoryShare[];
  rows: ExposureRow[];
  rows_total: number;
}

export interface RiskRule {
  id: string;
  title: string;
  categories: string[];
  min_risk: RiskLevel | null;
  direction: 'any' | 'forward' | 'backward';
  max_hops: number | null;
  min_share_bps: number;
  verdict: RiskLevel;
}

export interface RuleSet {
  id: string | null;
  name: string;
  version: number;
  rules: RiskRule[];
  owner: { kind: 'user' | 'team'; id: string; team_name: string | null } | null;
  created_at: string | null;
}

export interface RiskVerdict {
  rule: string;
  title: string;
  risk: RiskLevel;
  direction: TraceDirectionFlow;
  asset: TaintAsset;
  amount: string;
  share_bps: number;
  nearest: number | null;
  addresses: string[];
  grounds: RiskMark[];
}

export interface TraceRisk {
  method: TaintMethod;
  seeds: string[];
  exposures: Exposure[];
  compared: Exposure[];
  marks: AddressMarks[];
  verdicts: RiskVerdict[];
  rule_set: RuleSet;
  unopened: Array<{ address: string; asset: TaintAsset }>;
  gapped: boolean;
}

export interface TraceSettings {
  direction: TraceDirection;
  hops: number;
  minSharePercent: number;
  maxOrigins: number;
  stops: string[];
  method: TaintMethod;
  compare: boolean;
  ruleSet: string | null;
  followBridges: boolean;
  bridgeDataset: boolean;
  reachDays: number;
}

export interface TraceQuery extends TraceSettings {
  chain?: number;
  seeds: string[];
  from_block: number;
  to_block: number;
  ranges?: GraphQuery['ranges'];
  confirm_rpc?: boolean;
}

export interface GraphRoot {
  address: string;
  depth: number;
}

export type ChainFamily = 'evm' | 'tron';
export type ChainNetwork = 'mainnet' | 'testnet' | 'devnet';

export interface ChainInfo {
  chain_id: number;
  family: ChainFamily;
  network: ChainNetwork;
  name: string;
  slug: string;
  native_symbol: string;
  native_decimals: number;
  l2_of: number | null;
  rpc_nodes: number;
  screener?: string | null;
}

export type ActivityDirection = 'in' | 'out' | 'self';

export interface ActivityToken {
  address: string | null;
  symbol: string;
  decimals: number;
}

export interface ActivityEvent {
  tx_hash: string;
  block: number;
  exact: boolean;
  timestamp: number;
  direction: ActivityDirection;
  counterparty: string | null;
  amount: string;
  token: ActivityToken | null;
  action: string;
}

export interface ActivityResponse {
  chain_id: number;
  address: string;
  source: string;
  block_time_ms: number;
  cutoff_ms: number | null;
  events: ActivityEvent[];
}

export interface ChainsResponse {
  default_chain: number;
  chains: ChainInfo[];
}

export type GraphScope = 'roots' | 'blocks' | 'taint';

export interface GraphQuery {
  chain?: number;
  scope?: GraphScope;
  roots: GraphRoot[];
  from_block: number;
  to_block: number;
  ranges?: Array<{ from_block: number; to_block: number; source?: 'auto' | 'rpc' | 'dataset'; exact?: boolean }>;
  confirm_rpc?: boolean;
  min_share_bps?: number;
}

export interface RpcConfirmation {
  status: 'rpc_confirmation_required';
  message: string;
  span: BlockRangeSpan;
  missing: BlockRangeSpan[];
  missing_blocks: number;
  indexed_blocks: number;
  dataset_blocks: number;
  exact_blocks: number;
}

export interface GraphLimits {
  max_roots: number;
  max_depth: number;
  max_nodes: number;
  max_edges: number;
  max_blocks: number | null;
}

export interface CoverageResponse {
  chain_id: number;
  persisted: boolean;
  chain_head: number | null;
  lowest_block: number | null;
  highest_block: number | null;
  block_count: number;
  tx_count: number;
  ranges: BlockRangeSpan[];
  approximate: BlockRangeSpan[];
  dataset: DatasetInfo | null;
  limits: GraphLimits;
}

export interface DatasetInfo {
  name: string;
  exact_values: boolean;
  available_until: number | null;
}

export interface HeadResponse {
  chain_id: number;
  head: number;
}

export interface HistogramBucket {
  from_block: number;
  to_block: number;
  indexed_blocks: number;
  tx_count: number;
}

export interface HistogramResponse {
  span: BlockRangeSpan | null;
  bucket_size: number;
  buckets: HistogramBucket[];
}

export interface HistogramQuery {
  chain?: number;
  from_block?: number;
  to_block?: number;
  buckets?: number;
}
