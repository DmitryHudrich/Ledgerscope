import type { ReactNode } from 'react';

import { FONT_FAMILIES, type AnnotationFont, type AnnotationStyle, type AnnotationTool, type FillStyle, type StrokeStyle } from '../graph/annotations';
import { PanelSection, PanelTitle, cx } from './ui';

interface Props {
  tool: AnnotationTool;
  style: AnnotationStyle;
  onStyleChange: (style: AnnotationStyle) => void;
}

const STROKES = ['#4f8cff', '#78d7a0', '#ffbf69', '#ff7d8a', '#c89cff', '#f3f5f7', '#1e1e1e'];
const FILLS = ['#4f8cff', '#78d7a0', '#ffbf69', '#ff7d8a', '#c89cff', '#f3f5f7'];

const WIDTHS: Array<[number, string]> = [[1.5, 'Thin'], [3, 'Bold'], [5, 'Extra bold']];
const FILL_STYLES: Array<[FillStyle, string]> = [['none', 'No fill'], ['hachure', 'Hatch'], ['cross', 'Cross-hatch'], ['solid', 'Solid']];
const STROKE_STYLES: Array<[StrokeStyle, string]> = [['solid', 'Solid'], ['dashed', 'Dashed'], ['dotted', 'Dotted']];
const ROUGHNESS: Array<[number, string]> = [[0, 'Architect'], [1, 'Artist'], [2.4, 'Cartoonist']];
const SIZES: Array<[number, string]> = [[14, 'S'], [20, 'M'], [28, 'L'], [40, 'XL']];

function Label({ children }: { children: ReactNode }) {
  return <div className="mb-1.5 mt-3 text-[10px] font-medium uppercase tracking-[.07em] text-text-muted first:mt-0">{children}</div>;
}

function Swatches({ colors, value, onPick, label }: { colors: string[]; value: string; onPick: (color: string) => void; label: string }) {
  return (
    <div className="flex flex-wrap gap-1.5">
      {colors.map((color) => (
        <button
          key={color}
          type="button"
          aria-label={`${label} ${color}`}
          className="size-5 cursor-pointer rounded-[6px] border-2 border-transparent p-0 outline-none ring-offset-2 focus-visible:ring-2 focus-visible:ring-accent"
          style={{ backgroundColor: color, borderColor: value.toLowerCase() === color ? 'var(--text-primary)' : 'transparent' }}
          onClick={() => onPick(color)}
        />
      ))}
      <label
        className="relative grid size-5 cursor-pointer place-items-center overflow-hidden rounded-[6px] bg-[conic-gradient(#f44,#fd4,#4d8,#4af,#94f,#f4c,#f44)] outline-none [&:has(input:focus-visible)]:ring-2 [&:has(input:focus-visible)]:ring-accent"
        title="Custom color"
      >
        <span className="sr-only">Custom {label.toLowerCase()} color</span>
        <input type="color" value={value} className="absolute inset-0 size-full cursor-pointer opacity-0" onChange={(event) => onPick(event.target.value)} />
      </label>
    </div>
  );
}

function Segment<T extends string | number>({ options, value, onPick, render }: { options: Array<[T, string]>; value: T; onPick: (value: T) => void; render?: (value: T, label: string) => ReactNode }) {
  return (
    <div className="inline-flex overflow-hidden rounded-ui-sm border border-hairline">
      {options.map(([option, label]) => (
        <button
          key={String(option)}
          type="button"
          title={label}
          aria-label={label}
          aria-pressed={value === option}
          className={cx(
            'grid h-7 min-w-8 cursor-pointer place-items-center border-0 border-r border-hairline bg-transparent px-2 text-xs text-text-secondary outline-none last:border-r-0 hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)] focus-visible:ring-2 focus-visible:ring-accent',
            value === option && 'bg-[color-mix(in_srgb,var(--accent)_18%,transparent)] text-accent',
          )}
          onClick={() => onPick(option)}
        >
          {render ? render(option, label) : label}
        </button>
      ))}
    </div>
  );
}

function StrokePreview({ width, dash }: { width: number; dash?: string }) {
  return (
    <svg width="26" height="10" viewBox="0 0 26 10" aria-hidden="true">
      <path d="M2 5c6-3 12 3 22 0" fill="none" stroke="currentColor" strokeWidth={width} strokeLinecap="round" strokeDasharray={dash} />
    </svg>
  );
}

export function AnnotatePanel({ tool, style, onStyleChange }: Props) {
  const text = tool === 'text';
  const closed = tool === 'rectangle' || tool === 'ellipse' || tool === 'diamond';
  const drawing = tool !== 'text' && tool !== 'pencil';
  const set = (change: Partial<AnnotationStyle>) => onStyleChange({ ...style, ...change });

  return (
    <PanelSection className="border-b-0">
      <PanelTitle>Drawing style</PanelTitle>

      <Label>{text ? 'Text color' : 'Stroke'}</Label>
      <Swatches colors={STROKES} value={style.color} label="Stroke" onPick={(color) => set({ color })} />

      {closed && (
        <>
          <Label>Fill</Label>
          <Swatches colors={FILLS} value={style.fill} label="Fill" onPick={(fill) => set({ fill, fillStyle: style.fillStyle === 'none' ? 'hachure' : style.fillStyle })} />
          <div className="mt-2">
            <Segment options={FILL_STYLES} value={style.fillStyle} onPick={(fillStyle) => set({ fillStyle })} />
          </div>
        </>
      )}

      {text ? (
        <>
          <Label>Font</Label>
          <div className="grid grid-cols-2 gap-1.5">
            {(Object.keys(FONT_FAMILIES) as AnnotationFont[]).map((key) => (
              <button
                key={key}
                type="button"
                aria-pressed={style.font === key}
                className={cx(
                  'h-9 cursor-pointer rounded-ui-sm border border-hairline bg-transparent px-2 text-[17px] text-text-primary outline-none hover:border-hairline-strong focus-visible:ring-2 focus-visible:ring-accent',
                  style.font === key && 'border-accent bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-accent',
                )}
                style={{ fontFamily: FONT_FAMILIES[key].css, fontWeight: FONT_FAMILIES[key].weight }}
                onClick={() => set({ font: key })}
              >
                {FONT_FAMILIES[key].label} Аб
              </button>
            ))}
          </div>
          <Label>Size</Label>
          <Segment options={SIZES} value={style.fontSize} onPick={(fontSize) => set({ fontSize })} />
        </>
      ) : (
        <>
          <Label>Stroke width</Label>
          <Segment options={WIDTHS} value={style.strokeWidth} onPick={(strokeWidth) => set({ strokeWidth })} render={(width) => <StrokePreview width={width} />} />
        </>
      )}

      {drawing && (
        <>
          <Label>Stroke style</Label>
          <Segment
            options={STROKE_STYLES}
            value={style.strokeStyle}
            onPick={(strokeStyle) => set({ strokeStyle })}
            render={(value) => <StrokePreview width={2} dash={value === 'dashed' ? '6 4' : value === 'dotted' ? '1 4' : undefined} />}
          />
          <Label>Sloppiness</Label>
          <Segment options={ROUGHNESS} value={style.roughness} onPick={(roughness) => set({ roughness })} />
        </>
      )}

      <Label>Opacity</Label>
      <label className="grid gap-1 text-[11px] text-text-secondary">
        <span className="text-right tabular-nums">{Math.round(style.opacity * 100)}%</span>
        <input
          type="range"
          min={10}
          max={100}
          step={5}
          value={Math.round(style.opacity * 100)}
          className="w-full accent-accent"
          onChange={(event) => set({ opacity: Number(event.target.value) / 100 })}
        />
      </label>

      <p className="mb-0 mt-3 text-[11px] leading-relaxed text-text-muted">
        Pick a tool in the Annotate menu, then drag on the canvas. Text: Enter for a new line, Esc or Ctrl+Enter to finish.
      </p>
    </PanelSection>
  );
}
