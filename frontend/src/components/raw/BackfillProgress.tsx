import type { Backfill } from '../../api/raw';
import { formatCount } from '../../lib/format';

export function BackfillProgress({ status }: { status: Backfill }) {
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-text-secondary">
      <span className="tabular-nums">{`Blocks loaded: ${formatCount(status.done - status.failed)} of ${formatCount(status.total)}`}</span>
      {status.failed > 0 && <span className="tabular-nums text-critical">{`not loaded: ${formatCount(status.failed)}`}</span>}
      {status.note && <span>{status.note}</span>}
      {status.problem && (status.running || status.failed > 0) && (
        <span className="min-w-0 basis-full break-words text-[11px] text-text-muted" data-no-i18n>{status.problem}</span>
      )}
    </span>
  );
}
