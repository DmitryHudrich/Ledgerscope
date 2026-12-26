import type { AddressLabel } from '../api/types';
import { warningLabels } from '../graph/labels';
import { cx } from './ui';

export const WARNING_TONE = 'border-[color-mix(in_srgb,var(--critical)_45%,transparent)] bg-[color-mix(in_srgb,var(--critical)_12%,transparent)] text-critical';

export function WarningTags({ labels, className }: { labels: readonly AddressLabel[]; className?: string }) {
  const warnings = warningLabels(labels);
  if (warnings.length === 0) return null;
  return (
    <div className={cx('flex flex-wrap gap-1', className)}>
      {warnings.map((label) => (
        <span
          key={`${label.source}:${label.value}`}
          className={cx('inline-flex max-w-full items-center gap-1 rounded-ui-sm border px-1.5 py-px text-[11px] font-medium', WARNING_TONE)}
          title="A warning of the provider, not a name"
        >
          <span aria-hidden="true">⚠</span>
          <span className="truncate" data-no-i18n>{label.value}</span>
          <span className="font-normal opacity-75" data-no-i18n>{label.source}</span>
        </span>
      ))}
    </div>
  );
}
