import type { AnnotationStyle, AnnotationTool } from '../graph/annotations';
import { PanelSection, PanelTitle } from './ui';

interface Props {
  tool: AnnotationTool;
  style: AnnotationStyle;
  onStyleChange: (style: AnnotationStyle) => void;
}

const COLORS = ['#4f8cff', '#78d7a0', '#ffbf69', '#ff7d8a', '#c89cff', '#f3f5f7'];

export function AnnotatePanel({ tool, style, onStyleChange }: Props) {
  const text = tool === 'text';
  return (
    <PanelSection className="border-b-0">
      <PanelTitle>Drawing style</PanelTitle>
      <div className="text-[10px] font-medium uppercase tracking-[.07em] text-text-muted">Color</div>
      <div className="mt-1.5 flex gap-1.5">
        {COLORS.map((color) => (
          <button
            key={color}
            type="button"
            aria-label={`Use ${color}`}
            className="size-5 cursor-pointer rounded-full border-2 border-transparent p-0 outline-none ring-offset-2 focus-visible:ring-2 focus-visible:ring-accent"
            style={{ backgroundColor: color, borderColor: style.color === color ? 'var(--text-primary)' : 'transparent' }}
            onClick={() => onStyleChange({ ...style, color })}
          />
        ))}
        <label
          className="relative grid size-5 cursor-pointer place-items-center overflow-hidden rounded-full border-0 bg-[conic-gradient(#f44,#fd4,#4d8,#4af,#94f,#f4c,#f44)] p-0 outline-none ring-offset-2 [&:has(input:focus-visible)]:ring-2 [&:has(input:focus-visible)]:ring-accent"
          title="Custom color"
        >
          <span className="sr-only">Custom color</span>
          <input
            type="color"
            value={style.color}
            aria-label="Custom drawing color"
            className="absolute inset-0 size-full cursor-pointer opacity-0"
            onChange={(event) => onStyleChange({ ...style, color: event.target.value })}
          />
        </label>
      </div>
      <label className="mt-3 grid gap-1.5 text-[11px] text-text-secondary">
        <span className="flex justify-between">
          <span className="uppercase tracking-[.06em] text-text-muted">{text ? 'Text size' : 'Line width'}</span>
          <span className="tabular-nums">{text ? `${style.fontSize}px` : `${style.strokeWidth}px`}</span>
        </span>
        <input
          type="range"
          min={text ? 11 : 1}
          max={text ? 28 : 6}
          value={text ? style.fontSize : style.strokeWidth}
          className="w-full accent-accent"
          onChange={(event) => onStyleChange(text ? { ...style, fontSize: Number(event.target.value) } : { ...style, strokeWidth: Number(event.target.value) })}
        />
      </label>
      <p className="mb-0 mt-3 text-[11px] leading-relaxed text-text-muted">Pick a drawing tool in the Annotate menu, then drag on the canvas.</p>
    </PanelSection>
  );
}
