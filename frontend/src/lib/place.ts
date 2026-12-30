export const BRIDGE_PREFIX = 'bridge:';
const REMOTE_RE = /^(\d{1,20}):(.+)$/;

export function remotePlace(chain: number, address: string): string {
  return `${chain}:${address}`;
}

export function isBridgePlace(id: string): boolean {
  return id.startsWith(BRIDGE_PREFIX);
}

export function placeOf(id: string): { chain: number | null; address: string } {
  const found = REMOTE_RE.exec(id);
  return found ? { chain: Number(found[1]), address: found[2] } : { chain: null, address: id };
}

export function isRemotePlace(id: string): boolean {
  return REMOTE_RE.test(id);
}
