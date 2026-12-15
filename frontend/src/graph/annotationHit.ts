import type { Annotation } from './annotations';
import { annotationExtent } from './annotationDraw';

type Point = { x: number; y: number };

function segmentDistance(p: Point, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax;
  const dy = by - ay;
  const lengthSq = dx * dx + dy * dy;
  const t = lengthSq === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - ax) * dx + (p.y - ay) * dy) / lengthSq));
  return Math.hypot(p.x - (ax + t * dx), p.y - (ay + t * dy));
}

function polylineDistance(p: Point, points: Array<[number, number]>, closed: boolean): number {
  let best = Infinity;
  const count = closed ? points.length : points.length - 1;
  for (let index = 0; index < count; index += 1) {
    const a = points[index];
    const b = points[(index + 1) % points.length];
    best = Math.min(best, segmentDistance(p, a[0], a[1], b[0], b[1]));
  }
  return best;
}

function insidePolygon(p: Point, points: Array<[number, number]>): boolean {
  let inside = false;
  for (let i = 0, j = points.length - 1; i < points.length; j = i, i += 1) {
    const [xi, yi] = points[i];
    const [xj, yj] = points[j];
    if (yi > p.y !== yj > p.y && p.x < ((xj - xi) * (p.y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

export function annotationHit(item: Annotation, world: Point, scale: number): boolean {
  const stroke = item.strokeWidth ?? 2;
  const tolerance = Math.max(stroke / 2 + 3 / scale, 6 / scale);
  const filled = !!item.fillStyle && item.fillStyle !== 'none';
  const x = Math.min(item.x, item.x2);
  const y = Math.min(item.y, item.y2);
  const w = Math.abs(item.x2 - item.x);
  const h = Math.abs(item.y2 - item.y);

  switch (item.kind) {
    case 'text': {
      const box = annotationExtent(item);
      const pad = 4 / scale;
      return world.x >= box.minX - pad && world.x <= box.maxX + pad && world.y >= box.minY - pad && world.y <= box.maxY + pad;
    }
    case 'line':
    case 'arrow':
      return segmentDistance(world, item.x, item.y, item.x2, item.y2) <= tolerance;
    case 'pencil': {
      const points = item.points ?? [];
      if (points.length === 0) return false;
      const reach = tolerance + stroke;
      if (points.length === 1) return Math.hypot(world.x - points[0].x, world.y - points[0].y) <= reach;
      return polylineDistance(world, points.map((point) => [point.x, point.y]), false) <= reach;
    }
    case 'rectangle': {
      const corners: Array<[number, number]> = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
      if (filled && world.x >= x && world.x <= x + w && world.y >= y && world.y <= y + h) return true;
      return polylineDistance(world, corners, true) <= tolerance;
    }
    case 'diamond': {
      const corners: Array<[number, number]> = [[x + w / 2, y], [x + w, y + h / 2], [x + w / 2, y + h], [x, y + h / 2]];
      if (filled && insidePolygon(world, corners)) return true;
      return polylineDistance(world, corners, true) <= tolerance;
    }
    case 'ellipse': {
      const a = w / 2;
      const b = h / 2;
      if (a < 0.5 || b < 0.5) return Math.hypot(world.x - (x + a), world.y - (y + b)) <= tolerance + Math.max(a, b);
      const nx = (world.x - (x + a)) / a;
      const ny = (world.y - (y + b)) / b;
      const radius = Math.hypot(nx, ny);
      if (filled && radius <= 1) return true;
      return Math.abs(radius - 1) * Math.min(a, b) <= tolerance;
    }
    default:
      return false;
  }
}
