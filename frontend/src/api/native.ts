export type NativeOutcome = 'applied' | 'undone' | 'unknown';
export type NativeLinkKind = 'transfer' | 'call' | 'creation' | 'approval' | 'operation';

export interface NativeOrigin {
  part: 'transaction' | 'receipt' | 'log' | 'inner_call';
  index: number | null;
  path: string;
}

export interface NativeAmount {
  asset: { kind: 'native' | 'token' | 'issued'; id: string | null };
  item: string | null;
  amount: string;
  exact: boolean;
}

export interface NativeMemo {
  hex: string;
  text: string | null;
}

export type NativeDetail =
  | {
      kind: 'evm_transaction';
      tx_type: number | null;
      nonce: number | null;
      gas_limit: number | null;
      gas_used: number | null;
      gas_price: string | null;
      selector: string | null;
      input_bytes: number;
      revert_reason: string | null;
    }
  | { kind: 'evm_log'; log_index: number | null; topic: string | null }
  | {
      kind: 'evm_inner_call';
      call: string;
      depth: number;
      selector: string | null;
      gas_used: number | null;
      error: string | null;
    }
  | {
      kind: 'tron_transaction';
      result: string | null;
      revert_reason: string | null;
      note: NativeMemo | null;
      fee: number | null;
      fee_limit: number | null;
      energy_used: number | null;
      bandwidth_used: number | null;
    }
  | {
      kind: 'tron_contract';
      contract: string;
      selector: string | null;
      resource: string | null;
      parameters: string;
      parameters_cut: boolean;
    }
  | { kind: 'tron_log'; topic: string | null }
  | { kind: 'tron_inner_call'; hash: string | null; note: NativeMemo | null; rejected: boolean };

export interface NativeLink {
  order: number;
  origin: NativeOrigin;
  kind: NativeLinkKind;
  from: string | null;
  to: string | null;
  amount: NativeAmount | null;
  outcome: NativeOutcome;
  detail: NativeDetail;
}

export interface NativeUnrecognized {
  order: number;
  origin: NativeOrigin;
  reason: 'unknown_event' | 'unknown_operation' | 'unknown_call' | 'malformed';
  field: string | null;
  at: string | null;
  raw: string;
  raw_cut: boolean;
}

export interface NativeTransaction {
  tx_hash: string;
  block_number: number;
  tx_index: number;
  timestamp: number | null;
  outcome: NativeOutcome;
  operation: string | null;
  receipt_stored: boolean;
  inner_calls: 'stored' | 'not_stored' | 'no_code';
  detail: NativeDetail;
  links: NativeLink[];
  unrecognized: NativeUnrecognized[];
}
