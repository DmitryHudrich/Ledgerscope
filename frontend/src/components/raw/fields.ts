import { nativeDecimals, nativeSymbol } from '../../lib/chain';
import { formatUnits } from '../../lib/format';

const QUANTITIES = new Set([
  'nonce', 'gas', 'gasPrice', 'maxFeePerGas', 'maxPriorityFeePerGas', 'maxFeePerBlobGas', 'value', 'type',
  'transactionIndex', 'chainId', 'blockNumber', 'gasUsed', 'cumulativeGasUsed', 'effectiveGasPrice', 'status',
  'number', 'timestamp', 'baseFeePerGas', 'gasLimit', 'size', 'blobGasUsed', 'blobGasPrice', 'excessBlobGas',
  'difficulty', 'totalDifficulty', 'yParity',
]);

const GAS_PRICES = new Set(['gasPrice', 'maxFeePerGas', 'maxPriorityFeePerGas', 'effectiveGasPrice', 'baseFeePerGas']);

type Fields = Record<string, unknown>;

function record(value: unknown): Fields {
  return value !== null && typeof value === 'object' ? (value as Fields) : {};
}

function quantity(value: unknown): bigint | null {
  if (typeof value === 'number' && Number.isInteger(value)) return BigInt(value);
  if (typeof value !== 'string' || !/^0x[0-9a-f]+$/i.test(value)) return null;
  return BigInt(value);
}

export function native(value: bigint): string {
  return `${formatUnits(value, nativeDecimals())} ${nativeSymbol()}`;
}

function address(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  if (/^0x[0-9a-f]{40}$/i.test(value)) return value.toLowerCase();
  if (/^41[0-9a-f]{40}$/i.test(value)) return `0x${value.slice(2).toLowerCase()}`;
  return null;
}

export interface Summary {
  from: string | null;
  to: string | null;
  value: bigint | null;
  nonce: string;
  type: string;
  gasLimit: string;
  gasUsed: string;
  gasPrice: string;
  fee: bigint | null;
  ok: boolean | null;
  input: string;
  asset: { id: string; amount: bigint } | null;
  staked: bigint | null;
  bandwidth: string;
}

const TRX_MOVING = new Set(['TransferContract', 'TriggerSmartContract', 'CreateSmartContract']);

function assetId(value: unknown): string {
  if (typeof value !== 'string') return '?';
  if (!/^(3[0-9])+$/.test(value)) return value;
  return value.replace(/../g, (pair) => String.fromCharCode(parseInt(pair, 16)));
}

function text(value: bigint | null): string {
  return value === null ? '—' : value.toString();
}

function inputOf(data: unknown): string {
  if (typeof data !== 'string') return '—';
  const hex = data.replace(/^0x/, '');
  if (hex.length === 0) return '—';
  return `0x${hex.slice(0, 8)} · ${Math.ceil(hex.length / 2)} B`;
}

export function summarize(tx: unknown, receipt: unknown): Summary {
  const fields = record(tx);
  const result = record(receipt);
  if (fields.raw_data !== undefined) {
    const contracts = record(fields.raw_data).contract;
    const contract = record(Array.isArray(contracts) ? contracts[0] : null);
    const value = record(record(contract.parameter).value);
    const returns = Array.isArray(fields.ret) ? record(fields.ret[0]).contractRet : undefined;
    const usage = record(result.receipt);
    const type = typeof contract.type === 'string' ? contract.type : '—';
    const called = quantity(value.call_value ?? record(value.new_contract).call_value);
    const moved = type === 'TransferContract' ? quantity(value.amount) : TRX_MOVING.has(type) ? (called ?? 0n) : null;
    const sent = type === 'TransferAssetContract' ? quantity(value.amount) : null;
    const limit = quantity(record(fields.raw_data).fee_limit);
    return {
      from: address(value.owner_address),
      to: address(value.to_address ?? value.receiver_address ?? value.contract_address),
      value: moved,
      nonce: '—',
      type,
      gasLimit: limit === null ? '—' : native(limit),
      gasUsed: text(quantity(usage.energy_usage_total)),
      gasPrice: '—',
      fee: result.id === undefined ? null : (quantity(result.fee) ?? 0n),
      ok: typeof returns === 'string' ? returns === 'SUCCESS' : null,
      input: inputOf(value.data),
      asset: sent === null ? null : { id: assetId(value.asset_name), amount: sent },
      staked: quantity(value.balance ?? value.frozen_balance ?? value.unfreeze_balance),
      bandwidth: text(quantity(usage.net_usage)),
    };
  }
  const used = quantity(result.gasUsed);
  const price = quantity(result.effectiveGasPrice) ?? quantity(fields.gasPrice);
  const status = quantity(result.status);
  return {
    from: address(fields.from),
    to: address(fields.to),
    value: quantity(fields.value),
    nonce: text(quantity(fields.nonce)),
    type: text(quantity(fields.type)),
    gasLimit: text(quantity(fields.gas)),
    gasUsed: text(used),
    gasPrice: price === null ? '—' : formatUnits(price, 9),
    fee: used !== null && price !== null ? used * price : null,
    ok: status === null ? null : status === 1n,
    input: inputOf(fields.input),
    asset: null,
    staked: null,
    bandwidth: '—',
  };
}

export function flatten(value: unknown, prefix = '', rows: Array<[string, string, unknown]> = []): Array<[string, string, unknown]> {
  if (value !== null && typeof value === 'object') {
    for (const [key, inner] of Object.entries(value as Fields)) flatten(inner, prefix ? `${prefix}.${key}` : key, rows);
  } else if (prefix) {
    rows.push([prefix, prefix.slice(prefix.lastIndexOf('.') + 1), value]);
  }
  return rows;
}

export function shown(key: string, value: unknown): string {
  const number = QUANTITIES.has(key) && typeof value === 'string' ? quantity(value) : null;
  if (number === null) return String(value);
  if (GAS_PRICES.has(key)) return `${formatUnits(number, 9)} gwei`;
  if (key === 'value') return native(number);
  return number.toString();
}
