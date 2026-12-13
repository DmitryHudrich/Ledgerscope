import type { CoverageResponse } from '../api/types';
import { formatCount } from '../lib/format';

interface Props {
  coverage: CoverageResponse | null;
}

export function IndexedStrip({ coverage }: Props) {
  if (!coverage) return null;

  return (
    <div className="flex min-w-0 flex-none items-center gap-1.5 pl-1.5 pr-2 py-0.5 text-[10px] leading-[14px] text-text-muted">
      <span className="uppercase tracking-[0.07em]">Indexed</span>
      <span className="font-mono-ui tabular-nums">{formatCount(coverage.block_count)}</span>
    </div>
  );
}
