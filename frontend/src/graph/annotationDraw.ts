import rough from 'roughjs';
import type { Drawable } from 'roughjs/bin/core';
import type { RoughCanvas } from 'roughjs/bin/canvas';
import { getStroke } from 'perfect-freehand';

import { fontOf, type Annotation, type AnnotationFont } from './annotations';

interface View {
  x: number;
  y: number;
  k: number;
}

const generator = rough.generator();
const cache = new Map<string, { key: string; drawables: Drawable[] }>();
const CACHE_LIMIT = 600;
const FONT_SAMPLE = 'Aa Яя 0';

let roughCanvas: { canvas: HTMLCanvasElement; rc: RoughCanvas } | null = null;
let measureContext: CanvasRenderingContext2D | null = null;

function roughOf(canvas: HTMLCanvasElement): RoughCanvas {
  if (!roughCanvas || roughCanvas.canvas !== canvas) roughCanvas = { canvas, rc: rough.canvas(canvas) };
  return roughCanvas.rc;
}

function seedOf(item: Annotation): number {
  if (typeof item.seed === 'number') return item.seed;
  let hash = 7;
  for (let index = 0; index < item.id.length; index += 1) hash = (hash * 31 + item.id.charCodeAt(index)) | 0;
  return Math.abs(hash) + 1;
}

export function fontSpec(item: Annotation, scale = 1): string {
  const family = fontOf(item);
  return `${family.weight} ${(item.fontSize ?? 20) * scale}px ${family.css}`;
}

export function textLines(item: Annotation): string[] {
  return (item.text ?? '').split('\n');
}

export function textSize(item: Annotation): { width: number; height: number } {
  if (!measureContext) measureContext = document.createElement('canvas').getContext('2d');
  const size = item.fontSize ?? 20;
  const lines = textLines(item);
  const lineHeight = size * fontOf(item).lineHeight;
  if (!measureContext) return { width: Math.max(...lines.map((line) => line.length)) * size * 0.6, height: lines.length * lineHeight };
  measureContext.font = fontSpec(item);
  const width = Math.max(...lines.map((line) => measureContext?.measureText(line || ' ').width ?? 0));
  return { width, height: lines.length * lineHeight };
}

export function loadAnnotationFonts(): Promise<void> {
  const fonts: AnnotationFont[] = ['hand', 'script', 'clean', 'code'];
  return Promise.all(
    fonts.map((font) => document.fonts.load(`${fontOf({ font }).weight} 20px ${fontOf({ font }).css}`, FONT_SAMPLE)),
  ).then(() => undefined, () => undefined);
}

function dash(item: Annotation): number[] | undefined {
  const width = item.strokeWidth ?? 2;
  if (item.strokeStyle === 'dashed') return [width * 4, width * 3];
  if (item.strokeStyle === 'dotted') return [width * 0.6, width * 2.4];
  return undefined;
}

function options(item: Annotation, color: string) {
  const stroke = item.strokeWidth ?? 2;
  const filled = item.fillStyle && item.fillStyle !== 'none';
  return {
    seed: seedOf(item),
    roughness: item.roughness ?? 0,
    bowing: (item.roughness ?? 0) > 0 ? 1 : 0,
    stroke: item.color ?? color,
    strokeWidth: stroke,
    strokeLineDash: dash(item),
    fill: filled ? item.fill ?? item.color ?? color : undefined,
    fillStyle: item.fillStyle === 'cross' ? 'cross-hatch' : item.fillStyle === 'hachure' ? 'hachure' : 'solid',
    fillWeight: stroke * 0.6,
    hachureGap: Math.max(stroke * 4, 8),
    disableMultiStroke: (item.roughness ?? 0) === 0,
  };
}

function keyOf(item: Annotation, color: string): string {
  const last = item.points?.[item.points.length - 1];
  return [
    item.kind, item.x, item.y, item.x2, item.y2, item.points?.length ?? 0, last?.x, last?.y,
    item.color ?? color, item.strokeWidth, item.fill, item.fillStyle, item.strokeStyle, item.roughness, seedOf(item),
  ].join('|');
}

function arrowHead(item: Annotation, color: string): Drawable[] {
  const dx = item.x2 - item.x;
  const dy = item.y2 - item.y;
  const length = Math.hypot(dx, dy);
  if (length < 1) return [];
  const stroke = item.strokeWidth ?? 2;
  const head = Math.min(Math.max(stroke * 5, 14), length * 0.5);
  const angle = Math.atan2(dy, dx);
  const spread = Math.PI / 7.5;
  const opts = { ...options({ ...item, fillStyle: 'none', strokeStyle: 'solid' }, color), seed: seedOf(item) + 1 };
  return [-1, 1].map((side) =>
    generator.line(
      item.x2,
      item.y2,
      item.x2 - head * Math.cos(angle + side * spread),
      item.y2 - head * Math.sin(angle + side * spread),
      opts,
    ),
  );
}

function build(item: Annotation, color: string): Drawable[] {
  const x = Math.min(item.x, item.x2);
  const y = Math.min(item.y, item.y2);
  const w = Math.abs(item.x2 - item.x);
  const h = Math.abs(item.y2 - item.y);
  const opts = options(item, color);
  switch (item.kind) {
    case 'rectangle':
      return [generator.rectangle(x, y, w, h, opts)];
    case 'ellipse':
      return [generator.ellipse(x + w / 2, y + h / 2, w, h, { ...opts, curveFitting: 0.95 })];
    case 'diamond':
      return [generator.polygon([[x + w / 2, y], [x + w, y + h / 2], [x + w / 2, y + h], [x, y + h / 2]], opts)];
    case 'line':
      return [generator.line(item.x, item.y, item.x2, item.y2, opts)];
    case 'arrow':
      return [generator.line(item.x, item.y, item.x2, item.y2, opts), ...arrowHead(item, color)];
    default:
      return [];
  }
}

function drawables(item: Annotation, color: string): Drawable[] {
  const key = keyOf(item, color);
  const hit = cache.get(item.id);
  if (hit && hit.key === key) return hit.drawables;
  const made = build(item, color);
  if (cache.size >= CACHE_LIMIT) cache.delete(cache.keys().next().value as string);
  cache.set(item.id, { key, drawables: made });
  return made;
}

function freehandPath(item: Annotation): Path2D | null {
  const points = item.points;
  if (!points || points.length === 0) return null;
  const size = (item.strokeWidth ?? 2) * 2.6;
  const outline = getStroke(
    points.map((point) => [point.x, point.y]),
    { size, thinning: 0.55, smoothing: 0.6, streamline: 0.45, simulatePressure: true, last: true },
  );
  if (outline.length < 2) return null;
  const path = new Path2D();
  path.moveTo(outline[0][0], outline[0][1]);
  for (let index = 1; index < outline.length; index += 1) {
    const [px, py] = outline[index];
    const [nx, ny] = outline[(index + 1) % outline.length];
    path.quadraticCurveTo(px, py, (px + nx) / 2, (py + ny) / 2);
  }
  path.closePath();
  return path;
}

function drawText(ctx: CanvasRenderingContext2D, item: Annotation, color: string) {
  const size = item.fontSize ?? 20;
  const lineHeight = size * fontOf(item).lineHeight;
  ctx.font = fontSpec(item);
  ctx.fillStyle = item.color ?? color;
  ctx.textBaseline = 'alphabetic';
  textLines(item).forEach((line, index) => {
    ctx.fillText(line, item.x, item.y + size * 0.85 + index * lineHeight);
  });
}

export function drawAnnotations(ctx: CanvasRenderingContext2D, annotations: Annotation[], view: View, dpr: number, color: string) {
  if (annotations.length === 0) return;
  const rc = roughOf(ctx.canvas);
  ctx.save();
  ctx.setTransform(dpr * view.k, 0, 0, dpr * view.k, dpr * view.x, dpr * view.y);
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  for (const item of annotations) {
    ctx.globalAlpha = item.opacity ?? 0.92;
    if (item.kind === 'text') {
      drawText(ctx, item, color);
    } else if (item.kind === 'pencil') {
      const path = freehandPath(item);
      if (path) {
        ctx.fillStyle = item.color ?? color;
        ctx.fill(path);
      }
    } else {
      for (const drawable of drawables(item, color)) rc.draw(drawable);
    }
  }
  ctx.restore();
}

export function annotationExtent(item: Annotation) {
  const points = item.points ?? [];
  const xs = [item.x, item.x2, ...points.map((point) => point.x)];
  const ys = [item.y, item.y2, ...points.map((point) => point.y)];
  let minX = Math.min(...xs);
  let maxX = Math.max(...xs);
  let minY = Math.min(...ys);
  let maxY = Math.max(...ys);
  if (item.kind === 'text') {
    const size = textSize(item);
    maxX = item.x + size.width;
    maxY = item.y + size.height;
    minX = item.x;
    minY = item.y;
  }
  return { minX, minY, maxX, maxY };
}
