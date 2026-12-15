import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';

import { IconChevron, IconClose, IconDockBottom, IconDockCenter, IconDockLeft, IconDockRight, IconFloat, IconGrip } from '../Icons';
import { PinButton } from '../PinButton';
import { TabOverflow } from './TabOverflow';
import { Button, cx, focusRing } from '../ui';
import {
  DOCK_LIMITS,
  useDockStore,
  visibleTabs,
  type DockEdge,
  type DockGroup,
  type DockRect,
  type DockSource,
  type DockStore,
  type DockTarget,
} from './layout';

export interface DockWindow {
  id: string;
  title: string;
  icon: ReactNode;
  render: () => ReactNode;
  onClose: () => void;
  keep?: boolean;
}

interface Props {
  store: DockStore;
  windows: DockWindow[];
  open: string[];
  className?: string;
  children: ReactNode;
}

interface Size {
  w: number;
  h: number;
}

interface Entry {
  group: DockGroup;
  tabs: DockWindow[];
  active: DockWindow;
  style: CSSProperties;
  thickness: number;
  collapsed: boolean;
  rail: boolean;
  stacked: boolean;
  divided: boolean;
}

interface Splitter {
  key: string;
  edge: DockEdge;
  prev: Entry;
  next: Entry;
  style: CSSProperties;
  perShare: number;
  columns: { a: number; b: number; span: number } | null;
}

interface DragView {
  title: string;
  icon: ReactNode;
  group: string;
  x: number;
  y: number;
  ghost: boolean;
  preview: DockRect | null;
}

type ResizeDir = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';

const HANDLES: Array<[ResizeDir, string]> = [
  ['n', 'left-2.5 right-2.5 top-0 h-1.5 cursor-ns-resize'],
  ['s', 'bottom-0 left-2.5 right-2.5 h-1.5 cursor-ns-resize'],
  ['e', 'bottom-2.5 right-0 top-2.5 w-1.5 cursor-ew-resize'],
  ['w', 'bottom-2.5 left-0 top-2.5 w-1.5 cursor-ew-resize'],
  ['nw', 'left-0 top-0 size-2.5 cursor-nwse-resize'],
  ['ne', 'right-0 top-0 size-2.5 cursor-nesw-resize'],
  ['sw', 'bottom-0 left-0 size-2.5 cursor-nesw-resize'],
];

const EDGE_ICON: Record<DockEdge, (props: { size?: number }) => ReactNode> = {
  left: IconDockLeft,
  right: IconDockRight,
  bottom: IconDockBottom,
  center: IconDockCenter,
};

const SIDE_BORDER: Record<DockEdge, string> = {
  left: 'border-r',
  right: 'border-l',
  bottom: 'border-t',
  center: '',
};

const SPLIT_BAND = 0.25;

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

function fitRect(rect: DockRect, size: Size): DockRect {
  const w = Math.min(Math.max(rect.w, DOCK_LIMITS.floatMinWidth), size.w);
  const h = Math.min(Math.max(rect.h, DOCK_LIMITS.floatMinHeight), size.h);
  return { x: clamp(rect.x, 0, size.w - w), y: clamp(rect.y, 0, size.h - h), w, h };
}

const COLLAPSED = { header: 21, rail: 30 } as const;
const EDGE_LIST: readonly DockEdge[] = ['left', 'right', 'bottom'];

function thicknessOf(group: DockGroup, size: Size): number {
  return group.edge === 'bottom'
    ? Math.round(clamp(group.height, DOCK_LIMITS.minHeight, size.h - 120))
    : Math.round(clamp(group.width, DOCK_LIMITS.minWidth, size.w * 0.7));
}

function track(
  event: ReactPointerEvent<HTMLElement>,
  onMove: (moveEvent: PointerEvent) => void,
  onEnd: (endEvent: PointerEvent | null) => void,
  cursor: string,
) {
  const body = document.body.style;
  const previous = { cursor: body.cursor, userSelect: body.userSelect };
  let frame = 0;
  let pending: PointerEvent | null = null;
  const pointerId = event.pointerId;

  const flush = () => {
    frame = 0;
    if (pending) onMove(pending);
  };
  const move = (moveEvent: PointerEvent) => {
    if (moveEvent.pointerId !== pointerId) return;
    pending = moveEvent;
    if (!frame) frame = window.requestAnimationFrame(flush);
  };
  const cleanup = () => {
    window.cancelAnimationFrame(frame);
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('keydown', key, true);
    body.cursor = previous.cursor;
    body.userSelect = previous.userSelect;
  };
  const up = (upEvent: PointerEvent) => {
    if (upEvent.pointerId !== pointerId) return;
    cleanup();
    onEnd(upEvent);
  };
  const cancel = () => {
    cleanup();
    onEnd(null);
  };
  const key = (keyEvent: KeyboardEvent) => {
    if (keyEvent.key !== 'Escape') return;
    keyEvent.preventDefault();
    keyEvent.stopPropagation();
    cancel();
  };

  body.cursor = cursor;
  body.userSelect = 'none';
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('keydown', key, true);
}

export function DockArea({ store, windows, open, className, children }: Props) {
  const layout = useDockStore(store, (state) => state);
  const rootRef = useRef<HTMLElement>(null);
  const [size, setSize] = useState<Size>({ w: 0, h: 0 });
  const [drag, setDrag] = useState<DragView | null>(null);
  const suppressClick = useRef(false);
  const seen = useRef<Set<string>>(new Set(open));

  const openKey = open.join('|');
  const openSet = useMemo(() => new Set(openKey ? openKey.split('|') : []), [openKey]);
  const byId = useMemo(() => new Map(windows.map((window) => [window.id, window])), [windows]);

  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const apply = () => setSize((current) => (
      current.w === root.clientWidth && current.h === root.clientHeight ? current : { w: root.clientWidth, h: root.clientHeight }
    ));
    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(root);
    return () => observer.disconnect();
  }, []);

  useLayoutEffect(() => {
    for (const id of openSet) {
      if (!seen.current.has(id)) store.dispatch({ type: 'activate', id });
    }
    seen.current = new Set(openSet);
  }, [openSet, store]);

  const entries = useMemo(() => {
    const docked: Record<DockEdge, Entry[]> = { left: [], right: [], bottom: [], center: [] };
    const floating: Entry[] = [];
    for (const group of layout.groups) {
      const visible = visibleTabs(group, openSet);
      const tabs = visible.tabs.map((id) => byId.get(id)).filter((window): window is DockWindow => !!window);
      const active = (visible.active && byId.get(visible.active)) || tabs[0];
      if (!active) continue;
      const center = group.mode === 'docked' && group.edge === 'center';
      const entry: Entry = { group, tabs, active, style: {}, thickness: 0, collapsed: !center && layout.collapsed.includes(group.id), rail: false, stacked: false, divided: false };
      if (group.mode === 'floating') floating.push(entry);
      else docked[group.edge].push(entry);
    }

    interface Column {
      list: Entry[];
      allCollapsed: boolean;
      thick: number;
    }
    const columns: Record<DockEdge, Column[]> = { left: [], right: [], bottom: [], center: [] };
    const total: Record<DockEdge, number> = { left: 0, right: 0, bottom: 0, center: 0 };
    for (const edge of EDGE_LIST) {
      const list = docked[edge];
      if (list.length === 0) continue;
      const groups = edge === 'bottom'
        ? [list]
        : [...list.reduce((map, entry) => map.set(entry.group.col, [...(map.get(entry.group.col) ?? []), entry]), new Map<number, Entry[]>())]
          .sort((x, y) => x[0] - y[0])
          .map(([, entries]) => entries);
      columns[edge] = groups.map((entries) => {
        const allCollapsed = entries.every((entry) => entry.collapsed);
        const thick = allCollapsed
          ? edge === 'bottom' ? COLLAPSED.header : COLLAPSED.rail
          : Math.max(...entries.filter((entry) => !entry.collapsed).map((entry) => thicknessOf(entry.group, size)));
        return { list: entries, allCollapsed, thick };
      });
      total[edge] = columns[edge].reduce((sum, column) => sum + column.thick, 0);
    }

    const splitters: Splitter[] = [];
    for (const edge of EDGE_LIST) {
      let offset = 0;
      for (const { list, allCollapsed, thick } of columns[edge]) {
        const along = edge === 'bottom' ? size.w : Math.max(0, size.h - total.bottom);
        const fixedOf = (entry: Entry): number | null => {
          if (!entry.collapsed || allCollapsed) return null;
          return edge === 'bottom' ? COLLAPSED.rail : COLLAPSED.header;
        };
        const fixedTotal = list.reduce((sum, entry) => sum + (fixedOf(entry) ?? 0), 0);
        const shareTotal = list.reduce((sum, entry) => sum + (fixedOf(entry) === null ? entry.group.share : 0), 0);
        const perShare = shareTotal > 0 ? Math.max(0, along - fixedTotal) / shareTotal : 0;
        let cursor = 0;
        let previous: Entry | null = null;
        list.forEach((entry, index) => {
          const fixed = fixedOf(entry);
          const last = index === list.length - 1;
          const length = last ? Math.max(0, along - cursor) : Math.round(fixed ?? entry.group.share * perShare);
          entry.thickness = thick;
          entry.stacked = index > 0;
          entry.rail = entry.collapsed && (edge === 'bottom' ? !allCollapsed : allCollapsed);
          entry.style = edge === 'bottom'
            ? { bottom: 0, height: thick, left: cursor, width: length }
            : { [edge]: offset, width: thick, top: cursor, height: length };
          if (previous && fixed === null && fixedOf(previous) === null) {
            splitters.push({
              key: `${previous.group.id}:${entry.group.id}`,
              edge,
              prev: previous,
              next: entry,
              perShare,
              columns: null,
              style: edge === 'bottom'
                ? { bottom: 0, height: thick, left: cursor - 3, width: 6 }
                : { [edge]: offset, width: thick, top: cursor - 3, height: 6 },
            });
          }
          previous = entry;
          cursor += length;
        });
        if (edge !== 'bottom') offset += thick;
      }
    }
    const area: DockRect = {
      x: total.left,
      y: 0,
      w: Math.max(0, size.w - total.left - total.right),
      h: Math.max(0, size.h - total.bottom),
    };
    const centerColumns = [...docked.center.reduce((map, entry) => map.set(entry.group.col, [...(map.get(entry.group.col) ?? []), entry]), new Map<number, Entry[]>())]
      .sort((x, y) => x[0] - y[0]);
    const spanTotal = centerColumns.reduce((sum, [, list]) => sum + list[0].group.span, 0);
    const perSpan = spanTotal > 0 ? area.w / spanTotal : 0;
    let left = area.x;
    let previousColumn: { col: number; span: number; first: Entry } | null = null;
    centerColumns.forEach(([col, list], columnIndex) => {
      const span = list[0].group.span;
      const width = columnIndex === centerColumns.length - 1 ? Math.max(0, area.x + area.w - left) : Math.round(span * perSpan);
      const shareTotal = list.reduce((sum, entry) => sum + entry.group.share, 0);
      const perShare = shareTotal > 0 ? area.h / shareTotal : 0;
      let top = area.y;
      let previous: Entry | null = null;
      list.forEach((entry, index) => {
        const height = index === list.length - 1 ? Math.max(0, area.y + area.h - top) : Math.round(entry.group.share * perShare);
        entry.thickness = width;
        entry.stacked = index > 0;
        entry.divided = columnIndex > 0;
        entry.style = { left, top, width, height };
        if (previous) {
          splitters.push({
            key: `${previous.group.id}:${entry.group.id}`,
            edge: 'center',
            prev: previous,
            next: entry,
            perShare,
            columns: null,
            style: { left, width, top: top - 3, height: 6 },
          });
        }
        previous = entry;
        top += height;
      });
      if (previousColumn) {
        splitters.push({
          key: `col:${previousColumn.col}:${col}`,
          edge: 'center',
          prev: previousColumn.first,
          next: list[0],
          perShare: perSpan,
          columns: { a: previousColumn.col, b: col, span: previousColumn.span },
          style: { left: left - 3, width: 6, top: area.y, height: area.h },
        });
      }
      previousColumn = { col, span, first: list[0] };
      left += width;
    });
    for (const entry of floating) {
      const rect = fitRect(entry.group.rect, size);
      entry.style = { left: rect.x, top: rect.y, width: rect.w, height: entry.collapsed ? COLLAPSED.header : rect.h, zIndex: entry.group.z };
    }
    return {
      docked: [...docked.left, ...docked.right, ...docked.bottom],
      center: docked.center,
      floating,
      splitters,
      area,
      insets: { left: total.left, right: total.right, bottom: total.bottom },
    };
  }, [byId, layout.collapsed, layout.groups, openSet, size]);

  const activeKey = [...entries.docked, ...entries.center, ...entries.floating].map((entry) => entry.active.id).join('|');
  const contents = useMemo(() => {
    const map = new Map<string, ReactNode>();
    for (const id of activeKey ? activeKey.split('|') : []) {
      const window = byId.get(id);
      if (window && !window.keep) map.set(id, window.render());
    }
    return map;
  }, [activeKey, byId]);

  const hosts = useRef(new Map<string, HTMLDivElement>());
  const hostOf = useCallback((id: string) => {
    let host = hosts.current.get(id);
    if (!host) {
      host = document.createElement('div');
      host.className = 'absolute inset-0';
      hosts.current.set(id, host);
    }
    return host;
  }, []);
  const slots = useRef(new Map<string, (element: HTMLDivElement | null) => void>());
  const slotOf = (id: string) => {
    let slot = slots.current.get(id);
    if (!slot) {
      slot = (element) => {
        const host = hostOf(id);
        if (element && (host.parentElement !== element || element.childNodes.length !== 1)) element.replaceChildren(host);
      };
      slots.current.set(id, slot);
    }
    return slot;
  };
  const kept = windows.filter((window) => window.keep && openSet.has(window.id));

  const topZ = entries.floating.reduce((max, entry) => Math.max(max, entry.group.z), 0);

  const relative = (box: DOMRect, root: DOMRect): DockRect => ({
    x: box.left - root.left,
    y: box.top - root.top,
    w: box.width,
    h: box.height,
  });

  const edgePreview = (edge: DockEdge, group: DockGroup): DockRect => {
    const { left, right, bottom } = entries.insets;
    const inset = 4;
    if (edge === 'center') return { x: entries.area.x + inset, y: entries.area.y + inset, w: Math.max(0, entries.area.w - inset * 2), h: Math.max(0, entries.area.h - inset * 2) };
    if (edge === 'bottom') {
      const h = Math.min(group.height, size.h * 0.45);
      return { x: left + inset, y: size.h - bottom - h - inset, w: Math.max(0, size.w - left - right - inset * 2), h };
    }
    const w = Math.min(group.width, size.w * 0.4);
    return {
      x: edge === 'left' ? left + inset : size.w - right - w - inset,
      y: inset,
      w,
      h: Math.max(0, size.h - bottom - inset * 2),
    };
  };

  const startDrag = (event: ReactPointerEvent<HTMLElement>, entry: Entry, windowId: string | null) => {
    if (event.button !== 0) return;
    const root = rootRef.current;
    const frame = event.currentTarget.closest<HTMLElement>('[data-dock-group]');
    if (!root || !frame) return;
    event.preventDefault();
    const { group } = entry;
    const source: DockSource = windowId && entry.tabs.length > 1 ? { window: windowId } : { group: group.id };
    const shown = windowId ? byId.get(windowId) ?? entry.active : entry.active;
    const rootBox = root.getBoundingClientRect();
    const frameBox = frame.getBoundingClientRect();
    const startX = event.clientX;
    const startY = event.clientY;
    const offsetX = startX - frameBox.left;
    const offsetY = startY - frameBox.top;
    const movesFrame = 'group' in source && group.mode === 'floating';
    const startRect = fitRect(group.rect, size);
    let started = false;

    const targetAt = (clientX: number, clientY: number): { target: DockTarget | null; preview: DockRect | null } => {
      for (const node of document.elementsFromPoint(clientX, clientY)) {
        const strip = node.closest<HTMLElement>('[data-dock-tabs]');
        if (!strip || !root.contains(strip)) continue;
        const id = strip.dataset.dockTabs;
        if (!id || ('group' in source && id === group.id)) continue;
        const tab = node.closest<HTMLElement>('[data-dock-tab]')?.dataset.dockTab ?? null;
        const targetFrame = strip.closest<HTMLElement>('[data-dock-group]');
        return {
          target: { kind: 'group', group: id, before: tab },
          preview: targetFrame ? relative(targetFrame.getBoundingClientRect(), rootBox) : null,
        };
      }
      const px = clientX - rootBox.left;
      if (px <= DOCK_LIMITS.edgeZone || px >= rootBox.width - DOCK_LIMITS.edgeZone) {
        const side: DockEdge = px <= DOCK_LIMITS.edgeZone ? 'left' : 'right';
        return { target: { kind: 'edge', edge: side }, preview: edgePreview(side, group) };
      }
      for (const node of document.elementsFromPoint(clientX, clientY)) {
        const hit = node.closest<HTMLElement>('[data-dock-group]');
        if (!hit || !root.contains(hit)) continue;
        const hitId = hit.dataset.dockGroup;
        if (!hitId || (hitId === group.id && ('group' in source || entry.tabs.length < 2))) continue;
        const centerHit = entries.center.find((candidate) => candidate.group.id === hitId);
        if (centerHit) {
          const box = relative(hit.getBoundingClientRect(), rootBox);
          if (box.w <= 0 || box.h <= 0) continue;
          const fx = (clientX - rootBox.left - box.x) / box.w;
          const fy = (clientY - rootBox.top - box.y) / box.h;
          const sides = [
            { side: 'left', distance: fx },
            { side: 'right', distance: 1 - fx },
            { side: 'top', distance: fy },
            { side: 'bottom', distance: 1 - fy },
          ].sort((x, y) => x.distance - y.distance);
          const nearest = sides[0];
          if (nearest.distance > SPLIT_BAND) return { target: null, preview: null };
          const { col } = centerHit.group;
          if (nearest.side === 'left' || nearest.side === 'right') {
            const after = nearest.side === 'right';
            return {
              target: { kind: 'edge', edge: 'center', col: after ? col + 1 : col, newCol: true },
              preview: { ...box, x: after ? box.x + box.w / 2 : box.x, w: box.w / 2 },
            };
          }
          const siblings = entries.center.filter((candidate) => candidate.group.col === col);
          const at = siblings.findIndex((candidate) => candidate.group.id === hitId);
          const after = nearest.side === 'bottom';
          return {
            target: { kind: 'edge', edge: 'center', col, before: after ? siblings[at + 1]?.group.id ?? null : hitId },
            preview: { ...box, y: after ? box.y + box.h / 2 : box.y, h: box.h / 2 },
          };
        }
        if (hitId === group.id) continue;
        const hitGroup = entries.docked.find((entry) => entry.group.id === hitId)?.group;
        const siblings = entries.docked.filter((candidate) => candidate.group.edge === hitGroup?.edge && candidate.group.col === hitGroup.col);
        const at = siblings.findIndex((candidate) => candidate.group.id === hitId);
        if (at < 0) continue;
        const edge = siblings[at].group.edge;
        const box = relative(hit.getBoundingClientRect(), rootBox);
        const after = edge === 'bottom' ? clientX - rootBox.left > box.x + box.w / 2 : clientY - rootBox.top > box.y + box.h / 2;
        const half: DockRect = edge === 'bottom'
          ? { ...box, x: after ? box.x + box.w / 2 : box.x, w: box.w / 2 }
          : { ...box, y: after ? box.y + box.h / 2 : box.y, h: box.h / 2 };
        const before = after ? siblings[at + 1]?.group.id ?? null : hitId;
        return { target: { kind: 'edge', edge, before, col: siblings[at].group.col }, preview: half };
      }
      const x = clientX - rootBox.left;
      const y = clientY - rootBox.top;
      const zone = DOCK_LIMITS.edgeZone;
      const { area } = entries;
      const inCenter = entries.center.length === 0 && x >= area.x && x <= area.x + area.w && y >= area.y && y <= area.y + area.h;
      const edge: DockEdge | null = x <= zone ? 'left' : x >= rootBox.width - zone ? 'right' : y >= rootBox.height - zone ? 'bottom' : inCenter ? 'center' : null;
      if (!edge) return { target: null, preview: null };
      return { target: { kind: 'edge', edge }, preview: edgePreview(edge, group) };
    };

    const moved = (clientX: number, clientY: number): DockRect => ({
      ...startRect,
      x: startRect.x + clientX - startX,
      y: startRect.y + clientY - startY,
    });

    track(
      event,
      (moveEvent) => {
        if (!started && Math.hypot(moveEvent.clientX - startX, moveEvent.clientY - startY) < 4) return;
        started = true;
        const { preview } = targetAt(moveEvent.clientX, moveEvent.clientY);
        setDrag({ title: shown.title, icon: shown.icon, group: group.id, x: moveEvent.clientX, y: moveEvent.clientY, ghost: !movesFrame, preview });
        if (movesFrame) store.dispatch({ type: 'rect', group: group.id, rect: moved(moveEvent.clientX, moveEvent.clientY) });
      },
      (endEvent) => {
        setDrag(null);
        if (!started) return;
        suppressClick.current = true;
        window.setTimeout(() => {
          suppressClick.current = false;
        }, 0);
        if (!endEvent) {
          if (movesFrame) store.dispatch({ type: 'rect', group: group.id, rect: startRect });
          return;
        }
        const { target } = targetAt(endEvent.clientX, endEvent.clientY);
        if (movesFrame) {
          if (target) {
            store.dispatch({ type: 'rect', group: group.id, rect: startRect });
            store.dispatch({ type: 'drop', source, target });
          } else {
            store.dispatch({ type: 'rect', group: group.id, rect: moved(endEvent.clientX, endEvent.clientY) });
          }
          return;
        }
        if (target) {
          store.dispatch({ type: 'drop', source, target });
          return;
        }
        const { w, h } = group.rect;
        store.dispatch({
          type: 'drop',
          source,
          target: {
            kind: 'float',
            rect: {
              x: Math.round(endEvent.clientX - rootBox.left - Math.min(offsetX, w - 48)),
              y: Math.round(endEvent.clientY - rootBox.top - Math.min(offsetY, 16)),
              w,
              h,
            },
          },
        });
      },
      'grabbing',
    );
  };

  const startFloatResize = (event: ReactPointerEvent<HTMLElement>, group: DockGroup, dir: ResizeDir) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const start = fitRect(group.rect, size);
    const startX = event.clientX;
    const startY = event.clientY;
    const minW = DOCK_LIMITS.floatMinWidth;
    const minH = DOCK_LIMITS.floatMinHeight;
    const cursor = getComputedStyle(event.currentTarget).cursor;
    track(
      event,
      (moveEvent) => {
        const dx = moveEvent.clientX - startX;
        const dy = moveEvent.clientY - startY;
        let { x, y, w, h } = start;
        if (dir.includes('e')) w = clamp(start.w + dx, minW, size.w - start.x);
        if (dir.includes('s')) h = clamp(start.h + dy, minH, size.h - start.y);
        if (dir.includes('w')) {
          w = clamp(start.w - dx, minW, start.x + start.w);
          x = start.x + start.w - w;
        }
        if (dir.includes('n')) {
          h = clamp(start.h - dy, minH, start.y + start.h);
          y = start.y + start.h - h;
        }
        store.dispatch({ type: 'rect', group: group.id, rect: { x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) } });
      },
      (endEvent) => {
        if (!endEvent) store.dispatch({ type: 'rect', group: group.id, rect: start });
      },
      cursor,
    );
  };

  const startDockResize = (event: ReactPointerEvent<HTMLElement>, entry: Entry) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const { group, thickness } = entry;
    const startX = event.clientX;
    const startY = event.clientY;
    const delta = (moveEvent: PointerEvent) => (
      group.edge === 'left' ? moveEvent.clientX - startX : group.edge === 'right' ? startX - moveEvent.clientX : startY - moveEvent.clientY
    );
    track(
      event,
      (moveEvent) => store.dispatch({ type: 'size', group: group.id, size: thickness + delta(moveEvent) }),
      (endEvent) => {
        if (!endEvent) store.dispatch({ type: 'size', group: group.id, size: thickness });
      },
      group.edge === 'bottom' ? 'ns-resize' : 'ew-resize',
    );
  };

  const startSplit = (event: ReactPointerEvent<HTMLElement>, splitter: Splitter) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const { prev, next, edge, perShare, columns } = splitter;
    if (perShare <= 0) return;
    const startA = prev.group.share;
    const startX = event.clientX;
    const startY = event.clientY;
    if (columns) {
      track(
        event,
        (moveEvent) => store.dispatch({ type: 'span', edge, a: columns.a, b: columns.b, share: columns.span + (moveEvent.clientX - startX) / perShare }),
        (endEvent) => {
          if (!endEvent) store.dispatch({ type: 'span', edge, a: columns.a, b: columns.b, share: columns.span });
        },
        'ew-resize',
      );
      return;
    }
    track(
      event,
      (moveEvent) => {
        const delta = edge === 'bottom' ? moveEvent.clientX - startX : moveEvent.clientY - startY;
        store.dispatch({ type: 'split', a: prev.group.id, b: next.group.id, share: startA + delta / perShare });
      },
      (endEvent) => {
        if (!endEvent) store.dispatch({ type: 'split', a: prev.group.id, b: next.group.id, share: startA });
      },
      edge === 'bottom' ? 'ew-resize' : 'ns-resize',
    );
  };

  const resizeWithKeyboard = (event: ReactKeyboardEvent<HTMLElement>, entry: Entry) => {
    const step = event.shiftKey ? 64 : 16;
    const grow: Record<DockEdge, Record<string, number>> = {
      left: { ArrowRight: step, ArrowLeft: -step },
      right: { ArrowLeft: step, ArrowRight: -step },
      bottom: { ArrowUp: step, ArrowDown: -step },
      center: {},
    };
    if (entry.group.edge === 'center') return;
    const change = grow[entry.group.edge][event.key];
    if (change === undefined) return;
    event.preventDefault();
    store.dispatch({ type: 'size', group: entry.group.id, size: entry.thickness + change });
  };

  const toggleMode = (entry: Entry) => {
    const { group } = entry;
    store.dispatch({
      type: 'drop',
      source: { group: group.id },
      target: group.mode === 'floating' ? { kind: 'edge', edge: group.edge } : { kind: 'float', rect: group.rect },
    });
  };

  const renderFrame = (entry: Entry) => {
    const { group, tabs, active } = entry;
    const floating = group.mode === 'floating';
    const pinned = layout.pinned.includes(active.id);
    const single = tabs.length === 1;
    const DockIcon = EDGE_ICON[group.edge];
    const center = !floating && group.edge === 'center';
    const dragging = drag?.group === group.id;
    const expand = () => store.dispatch({ type: 'toggleCollapse', group: group.id });

    if (entry.rail) {
      return (
        <section
          key={group.id}
          data-dock-group={group.id}
          aria-label={active.title}
          className={cx('pointer-events-auto absolute flex min-h-0 flex-col items-center overflow-hidden bg-surface-1 border-hairline', group.edge === 'bottom' ? 'border-r border-t' : cx(SIDE_BORDER[group.edge], entry.stacked && 'border-t'))}
          style={entry.style}
        >
          <button
            type="button"
            aria-label={`Expand ${active.title}`}
            title={`Expand ${active.title}`}
            className={cx(
              'flex size-full cursor-pointer flex-col items-center gap-2 border-0 bg-transparent py-2 text-text-secondary hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)] hover:text-text-primary',
              focusRing,
            )}
            onClick={expand}
          >
            <span className="grid size-3 flex-none place-content-center [&_svg]:size-3">{active.icon}</span>
            <span className="text-[11px] font-semibold uppercase tracking-[0.08em] [writing-mode:vertical-rl]">{active.title}</span>
          </button>
        </section>
      );
    }

    return (
      <section
        key={group.id}
        data-dock-group={group.id}
        aria-label={active.title}
        className={cx(
          'pointer-events-auto absolute flex min-h-0 flex-col overflow-hidden',
          center ? 'bg-plane' : 'bg-surface-1',
          floating
            ? 'animate-drawer-in rounded-ui-lg border border-hairline shadow-pop'
            : cx('border-hairline', SIDE_BORDER[group.edge], entry.stacked && (group.edge === 'bottom' ? 'border-l' : 'border-t'), entry.divided && 'border-l'),
          dragging && drag?.ghost && 'opacity-60',
        )}
        style={entry.style}
        onPointerDownCapture={floating && group.z < topZ ? () => store.dispatch({ type: 'focus', group: group.id }) : undefined}
      >
        <header
          data-dock-tabs={group.id}
          className={cx('flex h-5 flex-none cursor-grab touch-none items-center gap-0.5 px-0.5 active:cursor-grabbing', entry.collapsed ? 'border-b-0' : 'border-b border-hairline')}
          onPointerDown={(event) => {
            if ((event.target as Element).closest('button')) return;
            startDrag(event, entry, null);
          }}
          onDoubleClick={(event) => {
            if ((event.target as Element).closest('button')) return;
            toggleMode(entry);
          }}
          onClick={(event) => {
            if (!entry.collapsed || suppressClick.current || (event.target as Element).closest('button')) return;
            expand();
          }}
        >
          <div role="tablist" aria-label="Panels" className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none]">
            {tabs.map((window) => {
              const selected = window.id === active.id;
              return (
                <button
                  key={window.id}
                  type="button"
                  role="tab"
                  data-dock-tab={window.id}
                  aria-selected={selected}
                  title={single ? undefined : `${window.title} · drag out to split, middle click to close`}
                  className={cx(
                    'flex h-[18px] min-w-[22px] cursor-pointer items-center gap-1 overflow-hidden rounded-ui-sm border-0 bg-transparent px-1 text-[10px] leading-none font-semibold uppercase tracking-[0.08em] [transition:background_120ms_ease,color_120ms_ease]',
                    selected ? 'shrink-[0.2]' : 'shrink',
                    single
                      ? 'cursor-grab text-text-secondary'
                      : selected
                        ? 'bg-[color-mix(in_srgb,var(--text-primary)_7%,transparent)] text-text-primary'
                        : 'text-text-muted hover:bg-[color-mix(in_srgb,var(--text-primary)_5%,transparent)] hover:text-text-primary',
                    focusRing,
                  )}
                  onPointerDown={(event) => {
                    event.stopPropagation();
                    startDrag(event, entry, window.id);
                  }}
                  onClick={() => {
                    if (suppressClick.current) return;
                    store.dispatch({ type: 'activate', id: window.id });
                  }}
                  onAuxClick={(event) => {
                    if (event.button === 1) window.onClose();
                  }}
                >
                  <span className="grid size-3 flex-none place-content-center [&_svg]:size-3">{window.icon}</span>
                  <span className="truncate">{window.title}</span>
                </button>
              );
            })}
          </div>
          <TabOverflow tabs={tabs} activeId={active.id} onPick={(id) => store.dispatch({ type: 'activate', id })} />
          <div className="flex flex-none items-center [&_button]:!size-[18px] [&_svg]:!size-3">
            {!center && <PinButton pinned={pinned} onToggle={() => store.dispatch({ type: 'pin', id: active.id })} />}
            {!center && <Button
              variant="ghost"
              icon
              onClick={expand}
              aria-label={entry.collapsed ? `Expand ${active.title}` : `Collapse ${active.title}`}
              aria-expanded={!entry.collapsed}
              title={entry.collapsed ? 'Expand' : 'Collapse to the title bar'}
            >
              <IconChevron size={14} className={entry.collapsed ? undefined : 'rotate-180'} />
            </Button>}
            <Button
              variant="ghost"
              icon
              onClick={() => toggleMode(entry)}
              aria-label={floating ? `Dock to the ${group.edge}` : 'Float window'}
              title={floating ? `Dock to the ${group.edge} (or drag to any edge)` : 'Float: detach into a movable window'}
            >
              {floating ? <DockIcon size={14} /> : <IconFloat size={14} />}
            </Button>
            <Button variant="ghost" icon onClick={active.onClose} aria-label={`Close ${active.title}`} title="Close">
              <IconClose size={14} />
            </Button>
          </div>
        </header>
        {!entry.collapsed && (active.keep ? (
          <div key={`slot:${active.id}`} ref={slotOf(active.id)} className="relative min-h-0 flex-1 overflow-hidden" />
        ) : (
          <div className="quiet-scroll flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain">
            {contents.get(active.id)}
          </div>
        ))}
        {entry.collapsed || center ? null : floating ? (
          <>
            {HANDLES.map(([dir, place]) => (
              <div
                key={dir}
                aria-hidden="true"
                className={cx('absolute z-10 touch-none hover:bg-[color-mix(in_srgb,var(--accent)_28%,transparent)]', place)}
                onPointerDown={(event) => startFloatResize(event, group, dir)}
              />
            ))}
            <div
              aria-hidden="true"
              className="absolute bottom-0 right-0 z-10 grid size-3.5 cursor-nwse-resize touch-none place-content-center text-hairline-strong hover:text-accent"
              onPointerDown={(event) => startFloatResize(event, group, 'se')}
            >
              <IconGrip size={14} />
            </div>
          </>
        ) : (
          <div
            role="separator"
            tabIndex={0}
            aria-label={`Resize ${active.title}`}
            aria-orientation={group.edge === 'bottom' ? 'horizontal' : 'vertical'}
            aria-valuenow={entry.thickness}
            className={cx(
              'group absolute z-10 touch-none outline-none',
              group.edge === 'bottom' && 'inset-x-0 top-0 h-1.5 cursor-ns-resize',
              group.edge === 'left' && 'inset-y-0 right-0 w-1.5 cursor-ew-resize',
              group.edge === 'right' && 'inset-y-0 left-0 w-1.5 cursor-ew-resize',
            )}
            onPointerDown={(event) => startDockResize(event, entry)}
            onKeyDown={(event) => resizeWithKeyboard(event, entry)}
          >
            <span
              aria-hidden="true"
              className={cx(
                'absolute bg-transparent transition-colors group-hover:bg-accent group-focus-visible:bg-accent',
                group.edge === 'bottom' && 'inset-x-0 top-0 h-px',
                group.edge === 'left' && 'inset-y-0 right-0 w-px',
                group.edge === 'right' && 'inset-y-0 left-0 w-px',
              )}
            />
          </div>
        )}
      </section>
    );
  };

  const renderSplitter = (splitter: Splitter) => {
    const vertical = splitter.edge === 'bottom' || splitter.columns !== null;
    return (
      <div
        key={splitter.key}
        role="separator"
        aria-orientation={vertical ? 'vertical' : 'horizontal'}
        aria-label="Resize panels"
        className={cx(
          'group pointer-events-auto absolute z-10 touch-none',
          vertical ? 'cursor-ew-resize' : 'cursor-ns-resize',
        )}
        style={splitter.style}
        onPointerDown={(event) => startSplit(event, splitter)}
      >
        <span
          aria-hidden="true"
          className={cx(
            'absolute bg-transparent transition-colors group-hover:bg-accent',
            vertical ? 'inset-y-0 left-1/2 w-px' : 'inset-x-0 top-1/2 h-px',
          )}
        />
      </div>
    );
  };

  const style = {
    '--investigation-w': `${entries.insets.left}px`,
    '--inspector-w': `${entries.insets.right}px`,
    '--sheet-h': `${entries.insets.bottom}px`,
  } as CSSProperties;

  return (
    <main ref={rootRef} className={className} style={style}>
      {size.w > 0 && (
        <div className="pointer-events-none absolute inset-0 z-0">
          {entries.center.map(renderFrame)}
          {entries.splitters.filter((splitter) => splitter.edge === 'center').map(renderSplitter)}
        </div>
      )}
      {children}
      {size.w > 0 && (
        <>
          <div className="pointer-events-none absolute inset-0 z-12">
            {entries.docked.map(renderFrame)}
            {entries.splitters.filter((splitter) => splitter.edge !== 'center').map(renderSplitter)}
          </div>
          <div className="pointer-events-none absolute inset-0 z-25">{entries.floating.map(renderFrame)}</div>
        </>
      )}
      {drag?.preview && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute z-30 rounded-ui-lg border border-accent bg-[color-mix(in_srgb,var(--accent)_10%,transparent)] [transition:left_90ms_ease,top_90ms_ease,width_90ms_ease,height_90ms_ease]"
          style={{ left: drag.preview.x, top: drag.preview.y, width: drag.preview.w, height: drag.preview.h }}
        />
      )}
      {drag?.ghost && (
        <div
          aria-hidden="true"
          className="pointer-events-none fixed z-50 flex h-6 items-center gap-1.5 rounded-ui-sm border border-hairline-strong bg-surface-2 px-2 text-[11px] font-semibold uppercase tracking-[0.08em] text-text-primary shadow-pop [&_svg]:size-[13px]"
          style={{ left: drag.x + 12, top: drag.y + 10 }}
        >
          {drag.icon}
          {drag.title}
        </div>
      )}
      {kept.map((window) => createPortal(window.render(), hostOf(window.id), window.id))}
    </main>
  );
}
