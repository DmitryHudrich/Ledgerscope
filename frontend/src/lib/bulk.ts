export const BULK_CHUNK = 100;

export function chunked<T>(items: T[], size = BULK_CHUNK): T[][] {
  const out: T[][] = [];
  for (let index = 0; index < items.length; index += size) out.push(items.slice(index, index + size));
  return out;
}

export interface BulkOutcome {
  done: number;
  failed: Array<{ item: string; reason: string }>;
}

export async function runBulk(
  items: string[],
  work: (item: string) => Promise<unknown>,
  concurrency = 6,
): Promise<BulkOutcome> {
  const outcome: BulkOutcome = { done: 0, failed: [] };
  let cursor = 0;
  const worker = async () => {
    while (cursor < items.length) {
      const item = items[cursor++];
      try {
        await work(item);
        outcome.done += 1;
      } catch (cause) {
        outcome.failed.push({ item, reason: cause instanceof Error ? cause.message : String(cause) });
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(concurrency, items.length) }, worker));
  return outcome;
}

export function outcomeText(outcome: BulkOutcome, noun: string): string {
  if (outcome.failed.length === 0) return `${outcome.done} ${noun}`;
  const reason = outcome.failed[0].reason;
  return `${outcome.done} ${noun}, ${outcome.failed.length} failed: ${reason}`;
}
