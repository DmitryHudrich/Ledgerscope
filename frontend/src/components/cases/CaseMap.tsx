import { useMemo } from 'react';

import type { CanvasInfo } from '../../api/account';
import type { CanvasPreview } from '../../api/cases';
import type { ChainInfo } from '../../api/types';
import { CARD, THUMB, layoutMap, mapLinks, thumbnail } from '../../lib/caseMap';
import type { CaseData } from '../../lib/useCase';
import { cx } from '../ui';

const TITLE_LENGTH = 24;

export function clipped(text: string): string {
  const letters = [...text];
  return letters.length > TITLE_LENGTH ? `${letters.slice(0, TITLE_LENGTH - 1).join('')}…` : text;
}

export function CanvasThumb({ preview }: { preview: CanvasPreview | undefined }) {
  const points = useMemo(() => (preview ? thumbnail(preview) : []), [preview]);
  return (
    <g transform={`translate(${(CARD.width - THUMB.width) / 2} 10)`}>
      <rect width={THUMB.width} height={THUMB.height} rx={4} className="fill-plane" />
      {preview?.lines.map(([from, to]) => points[from] && points[to] && (
        <line key={`${from}-${to}`} x1={points[from][0]} y1={points[from][1]} x2={points[to][0]} y2={points[to][1]} className="stroke-text-muted" strokeOpacity={0.45} strokeWidth={0.8} />
      ))}
      {points.map(([x, y], at) => <circle key={at} cx={x} cy={y} r={2.4} className="fill-accent" />)}
    </g>
  );
}

export function CaseMap({ data, chains, previews, openId, selected, onSelect, onOpen }: {
  data: CaseData;
  chains: ChainInfo[];
  previews: Map<string, CanvasPreview>;
  openId: string | null;
  selected: string | null;
  onSelect: (id: string | null) => void;
  onOpen: (canvas: CanvasInfo) => void;
}) {
  const links = useMemo(() => mapLinks(data.shared), [data.shared]);
  const ids = data.canvases.map((canvas) => canvas.id).join('|');
  const layout = useMemo(() => layoutMap(ids ? ids.split('|') : [], links), [ids, links]);
  const checks = useMemo(() => {
    const open = new Map<string, number>();
    for (const comment of data.comments) {
      if (comment.check === 'open' && comment.canvas_id) open.set(comment.canvas_id, (open.get(comment.canvas_id) ?? 0) + 1);
    }
    return open;
  }, [data.comments]);

  return (
    <svg
      viewBox={`0 0 ${layout.width} ${layout.height}`}
      className="m-auto block h-full w-full"
      style={{ minWidth: layout.width * 0.7, minHeight: layout.height * 0.7, maxWidth: layout.width * 1.4 }}
      role="group"
      aria-label="Canvases of the case joined by common addresses"
      onClick={(event) => event.target === event.currentTarget && onSelect(null)}
    >
      {links.map((link) => {
        const from = layout.places.get(link.from);
        const to = layout.places.get(link.to);
        if (!from || !to) return null;
        const active = selected === link.from || selected === link.to;
        return (
          <line
            key={`${link.from}|${link.to}`}
            x1={from.x}
            y1={from.y}
            x2={to.x}
            y2={to.y}
            className={active ? 'stroke-accent' : 'stroke-text-muted'}
            strokeOpacity={active ? 0.9 : 0.4}
            strokeWidth={1.2 + Math.min(4, Math.log2(link.shared + 1))}
          />
        );
      })}
      {data.canvases.map((canvas) => {
        const place = layout.places.get(canvas.id);
        if (!place) return null;
        const chain = chains.find((item) => item.chain_id === canvas.chain_id)?.name ?? String(canvas.chain_id);
        const preview = previews.get(canvas.id);
        const open = checks.get(canvas.id) ?? 0;
        return (
          <g
            key={canvas.id}
            transform={`translate(${place.x - CARD.width / 2} ${place.y - CARD.height / 2})`}
            role="button"
            tabIndex={0}
            aria-pressed={selected === canvas.id}
            aria-label={canvas.title}
            data-no-i18n
            className="group cursor-pointer outline-none"
            onClick={() => onSelect(canvas.id)}
            onDoubleClick={() => onOpen(canvas)}
            onKeyDown={(event) => {
              if (event.key !== 'Enter' && event.key !== ' ') return;
              event.preventDefault();
              onSelect(canvas.id);
            }}
          >
            <title>{canvas.title}</title>
            <rect
              width={CARD.width}
              height={CARD.height}
              rx={8}
              strokeWidth={selected === canvas.id ? 2 : 1}
              className={cx('fill-surface-2 group-focus-visible:stroke-accent', selected === canvas.id ? 'stroke-accent' : 'stroke-hairline-strong')}
            />
            <CanvasThumb preview={preview} />
            <text x={12} y={101} className="fill-text-primary text-[13px] font-medium">{clipped(canvas.title)}</text>
            <text x={12} y={119} className="fill-text-muted text-[11px]">{preview ? `${chain} · ${preview.nodes}` : chain}</text>
            {canvas.id === openId && <circle cx={CARD.width - 14} cy={115} r={4} className="fill-good" />}
            {open > 0 && (
              <g transform={`translate(${CARD.width - 8} 8)`}>
                <circle r={10} className="fill-series-token" />
                <text textAnchor="middle" dy={4} className="fill-plane text-[11px] font-semibold">{open}</text>
              </g>
            )}
          </g>
        );
      })}
      {links.map((link) => {
        const from = layout.places.get(link.from);
        const to = layout.places.get(link.to);
        if (!from || !to) return null;
        const half = 9 + String(link.shared).length * 3;
        return (
          <g key={`${link.from}|${link.to}`} transform={`translate(${(from.x + to.x) / 2} ${(from.y + to.y) / 2})`} pointerEvents="none" data-no-i18n>
            <rect x={-half} y={-10} width={half * 2} height={20} rx={10} className="fill-surface-1 stroke-hairline-strong" />
            <text textAnchor="middle" dy={4} className="fill-text-secondary text-[11px]">{link.shared}</text>
          </g>
        );
      })}
    </svg>
  );
}
