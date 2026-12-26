import { useMemo, useRef } from 'react';

import type { CanvasPreview } from '../../api/cases';
import { CARD } from '../../lib/caseMap';
import { useCasePreview, useSeen, type CasePreviewData } from '../../lib/useCasePreview';
import { cx } from '../ui';
import { CanvasThumb, clipped } from './CaseMap';

const PAD = 18;
const DOTS = { backgroundImage: 'radial-gradient(var(--hairline) 1px, transparent 1px)', backgroundSize: '12px 12px' };

function Drawing({ data, titles, checks }: { data: CasePreviewData; titles?: Map<string, string>; checks?: Map<string, number> }) {
  const { places } = data.layout;
  const box = useMemo(() => {
    const all = [...places.values()];
    const left = Math.min(...all.map((place) => place.x)) - CARD.width / 2 - PAD;
    const top = Math.min(...all.map((place) => place.y)) - CARD.height / 2 - PAD;
    const right = Math.max(...all.map((place) => place.x)) + CARD.width / 2 + PAD;
    const bottom = Math.max(...all.map((place) => place.y)) + CARD.height / 2 + PAD;
    return `${left} ${top} ${right - left} ${bottom - top}`;
  }, [places]);
  return (
    <svg viewBox={box} className="block h-full w-full" aria-hidden="true" data-no-i18n>
      {data.links.map((link) => {
        const from = places.get(link.from);
        const to = places.get(link.to);
        return from && to && (
          <line key={`${link.from}|${link.to}`} x1={from.x} y1={from.y} x2={to.x} y2={to.y} className="stroke-accent" strokeOpacity={0.55} strokeWidth={2 + Math.min(5, Math.log2(link.shared + 1))} />
        );
      })}
      {data.previews.map((preview: CanvasPreview) => {
        const place = places.get(preview.canvas_id);
        if (!place) return null;
        const title = titles?.get(preview.canvas_id);
        const open = checks?.get(preview.canvas_id) ?? 0;
        return (
          <g key={preview.canvas_id} transform={`translate(${place.x - CARD.width / 2} ${place.y - CARD.height / 2})`}>
            <rect width={CARD.width} height={CARD.height} rx={9} className="fill-surface-2 stroke-hairline-strong" strokeWidth={1.4} />
            <CanvasThumb preview={preview} />
            {title
              ? <text x={12} y={110} className="fill-text-primary text-[14px] font-medium">{clipped(title)}</text>
              : <rect x={12} y={100} width={96} height={9} rx={4.5} className="fill-hairline-strong" />}
            {open > 0 && <circle cx={CARD.width - 10} cy={10} r={7} className="fill-series-token" />}
          </g>
        );
      })}
    </svg>
  );
}

export function CaseSketch({ userId, caseId, className, titles, checks }: {
  userId: string;
  caseId: string;
  className?: string;
  titles?: Map<string, string>;
  checks?: Map<string, number>;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const seen = useSeen(box);
  const { data, failed } = useCasePreview(userId, caseId, seen);
  return (
    <span ref={box} className={cx('relative block overflow-hidden bg-plane', className)} style={DOTS}>
      {data && data.previews.length > 0 && <Drawing data={data} titles={titles} checks={checks} />}
      {data?.previews.length === 0 && (
        <span className="absolute inset-0 m-auto grid h-2/5 w-2/5 place-items-center rounded-ui-lg border border-dashed border-hairline-strong text-[11px] text-text-muted">Empty</span>
      )}
      {!data && !failed && <span className="absolute inset-0 m-auto h-2/5 w-2/5 rounded-ui-lg bg-hairline motion-safe:animate-pulse" aria-hidden="true" />}
      {!data && failed && <span className="absolute inset-0 grid place-items-center text-[11px] text-text-muted">No preview</span>}
    </span>
  );
}
