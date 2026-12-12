import { useMemo } from 'react';

import type { CoverageResponse } from '../api/types';
import { formatCount } from '../lib/format';
import { BlockSpanText } from './BlockSpanText';
import { cx } from './ui';

interface Props {
  coverage: CoverageResponse | null;
}

export function IndexedStrip({ coverage }: Props) {
  const rows = useMemo(() => {
    const approximate = coverage?.approximate ?? [];
    return [...(coverage?.ranges ?? [])]
      .sort((a, b) => a.from_block - b.from_block)
      .map((range) => ({
        range,
        approximate: approximate.some((item) => item.from_block <= range.to_block && item.to_block >= range.from_block),
      }));
  }, [coverage]);

  if (!coverage) return null;

  return (
    <div className="flex min-w-0 flex-none items-start gap-2 pl-1.5 pr-2 py-0.5 text-[10px] leading-[14px] text-text-muted">
      <span className="flex-none whitespace-nowrap uppercase tracking-[0.07em]">
        Indexed · {formatCount(coverage.block_count)}
      </span>
      {rows.length === 0 ? (
        <span>nothing yet</span>
      ) : (
        <ul className="m-0 flex max-h-[56px] min-w-0 flex-1 list-none flex-wrap gap-x-2.5 overflow-y-auto p-0 font-mono-ui tabular-nums">
          {rows.map(({ range, approximate }) => (
            <li
              key={range.from_block}
              className={cx('whitespace-nowrap', approximate && 'text-series-focus')}
              title={`${formatCount(range.block_count)} blocks${approximate ? ', approximate values from the dataset' : ''}`}
            >
              <BlockSpanText from={range.from_block} to={range.to_block} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
