import type { Annotation, NodeBind } from './annotations';
import { annotationExtent } from './annotationDraw';
import type { GraphModel, GraphNode } from './model';

type Point = { x: number; y: number };
type Finder = (point: Point) => GraphNode | null;

const SNAP_GAP = 3;

function shift(point: Point, bind: NodeBind | undefined, model: GraphModel): Point {
  if (!bind) return point;
  const node = model.byId.get(bind.node);
  if (!node || node.x === undefined || node.y === undefined) return point;
  return { x: point.x + node.x - bind.x, y: point.y + node.y - bind.y };
}

export function resolveAnnotation(item: Annotation, model: GraphModel): Annotation {
  if (!item.anchor && !item.from && !item.to) return item;
  if (item.anchor) {
    const node = model.byId.get(item.anchor.node);
    if (!node || node.x === undefined || node.y === undefined) return item;
    const dx = node.x - item.anchor.x;
    const dy = node.y - item.anchor.y;
    if (dx === 0 && dy === 0) return item;
    return {
      ...item,
      x: item.x + dx,
      y: item.y + dy,
      x2: item.x2 + dx,
      y2: item.y2 + dy,
      points: item.points?.map((point) => ({ x: point.x + dx, y: point.y + dy })),
    };
  }
  const start = shift({ x: item.x, y: item.y }, item.from, model);
  const end = shift({ x: item.x2, y: item.y2 }, item.to, model);
  if (start.x === item.x && start.y === item.y && end.x === item.x2 && end.y === item.y2) return item;
  return { ...item, x: start.x, y: start.y, x2: end.x, y2: end.y };
}

export function resolveAnnotations(items: Annotation[], model: GraphModel): Annotation[] {
  let changed = false;
  const out = items.map((item) => {
    const next = resolveAnnotation(item, model);
    if (next !== item) changed = true;
    return next;
  });
  return changed ? out : items;
}

function bindOf(node: GraphNode): NodeBind {
  return { node: node.id, x: node.x ?? 0, y: node.y ?? 0 };
}

function snapped(point: Point, node: GraphNode, toward: Point): Point {
  const cx = node.x ?? point.x;
  const cy = node.y ?? point.y;
  const dx = toward.x - cx;
  const dy = toward.y - cy;
  const length = Math.hypot(dx, dy);
  if (length < 1) return point;
  const reach = node.r + SNAP_GAP;
  return { x: cx + (dx / length) * reach, y: cy + (dy / length) * reach };
}

export function bindAnnotation(item: Annotation, find: Finder, snap: boolean): Annotation {
  const { anchor: _anchor, from: _from, to: _to, ...rest } = item;
  if (item.kind === 'arrow' || item.kind === 'line') {
    const startNode = find({ x: item.x, y: item.y });
    const endNode = find({ x: item.x2, y: item.y2 });
    let start = { x: item.x, y: item.y };
    let end = { x: item.x2, y: item.y2 };
    if (snap) {
      const origin = start;
      const target = end;
      if (startNode) start = snapped(origin, startNode, endNode ? { x: endNode.x ?? target.x, y: endNode.y ?? target.y } : target);
      if (endNode) end = snapped(target, endNode, startNode ? { x: startNode.x ?? origin.x, y: startNode.y ?? origin.y } : origin);
    }
    return {
      ...rest,
      x: start.x,
      y: start.y,
      x2: end.x,
      y2: end.y,
      from: startNode ? bindOf(startNode) : undefined,
      to: endNode ? bindOf(endNode) : undefined,
    };
  }
  const box = annotationExtent(item);
  const target =
    find({ x: (box.minX + box.maxX) / 2, y: (box.minY + box.maxY) / 2 }) ??
    find({ x: item.x, y: item.y });
  return { ...rest, anchor: target ? bindOf(target) : undefined };
}

export function boundNodes(item: Annotation, model: GraphModel): GraphNode[] {
  const ids = [item.anchor?.node, item.from?.node, item.to?.node].filter((id): id is string => !!id);
  return ids.flatMap((id) => {
    const node = model.byId.get(id);
    return node ? [node] : [];
  });
}
