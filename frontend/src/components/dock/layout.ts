import { useSyncExternalStore } from 'react';

export type DockEdge = 'left' | 'right' | 'bottom' | 'center';
export type DockSide = 'left' | 'right' | 'top' | 'bottom';
export type DockMode = 'docked' | 'floating';

export interface DockRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface DockGroup {
  id: string;
  tabs: string[];
  active: string;
  mode: DockMode;
  edge: DockEdge;
  col: number;
  width: number;
  height: number;
  share: number;
  span: number;
  rect: DockRect;
  z: number;
  host?: string;
  side?: DockSide;
}

export interface DockLayout {
  groups: DockGroup[];
  pinned: string[];
  collapsed: string[];
}

export type DockSource = { group: string } | { window: string };

export type DockTarget =
  | { kind: 'edge'; edge: DockEdge; before?: string | null; col?: number; newCol?: boolean }
  | { kind: 'attach'; host: string; side: DockSide; before: string | null }
  | { kind: 'group'; group: string; before: string | null }
  | { kind: 'float'; rect: DockRect };

export type DockAction =
  | { type: 'activate'; id: string; reveal?: boolean }
  | { type: 'focus'; group: string }
  | { type: 'pin'; id: string }
  | { type: 'collapse'; ids: string[] }
  | { type: 'toggleCollapse'; group: string }
  | { type: 'toggleAll'; ids: string[] }
  | { type: 'rect'; group: string; rect: DockRect }
  | { type: 'size'; group: string; size: number }
  | { type: 'split'; a: string; b: string; share: number }
  | { type: 'span'; edge: DockEdge; a: number; b: number; share: number }
  | { type: 'drop'; source: DockSource; target: DockTarget }
  | { type: 'duplicate'; id: string }
  | { type: 'remove'; id: string }
  | { type: 'reset' };

export const DOCK_LIMITS = {
  minWidth: 200,
  maxWidth: 1400,
  minHeight: 120,
  maxHeight: 2400,
  floatMinWidth: 220,
  floatMinHeight: 140,
  edgeZone: 8,
  dropBand: 32,
  attachBand: 96,
} as const;

export const EDGES: readonly DockEdge[] = ['left', 'right', 'bottom', 'center'];

const VERSION = 1;
const SHARE_MIN = 0.15;
const SHARE_MAX = 10;
const MAX_GROUPS = 256;
export const MAX_COPIES = 9;
const COPY_PATTERN = /^(.+)~([2-9])$/;
const MAX_COLS = 4;
const MAX_STORED = 200_000;
const COORD = 100_000;
const ID_PATTERN = /^[\w-]{1,48}$/;

let counter = 0;

export function baseOf(id: string): string {
  return COPY_PATTERN.exec(id)?.[1] ?? id;
}

export function copyOf(id: string): number {
  return Number(COPY_PATTERN.exec(id)?.[2] ?? 1);
}

export function copiesIn(layout: DockLayout, id: string): string[] {
  const base = baseOf(id);
  return layout.groups.flatMap((group) => group.tabs).filter((tab) => tab !== base && baseOf(tab) === base).sort((a, b) => copyOf(a) - copyOf(b));
}

export function withCopies(layout: DockLayout, open: ReadonlySet<string>): Set<string> {
  const all = new Set(open);
  for (const group of layout.groups) for (const tab of group.tabs) if (open.has(baseOf(tab))) all.add(tab);
  return all;
}

function newGroupId(): string {
  counter += 1;
  return `g-${Date.now().toString(36)}-${counter}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function bounded(value: unknown, fallback: number, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return fallback;
  return Math.round(Math.min(max, Math.max(min, value)));
}

function readRect(value: unknown, fallback: DockRect): DockRect {
  if (!isRecord(value)) return fallback;
  return {
    x: bounded(value.x, fallback.x, -COORD, COORD),
    y: bounded(value.y, fallback.y, -COORD, COORD),
    w: bounded(value.w, fallback.w, DOCK_LIMITS.floatMinWidth, COORD),
    h: bounded(value.h, fallback.h, DOCK_LIMITS.floatMinHeight, COORD),
  };
}

function isEdge(value: unknown): value is DockEdge {
  return typeof value === 'string' && (EDGES as readonly string[]).includes(value);
}

function isSide(value: unknown): value is DockSide {
  return value === 'left' || value === 'right' || value === 'top' || value === 'bottom';
}

export function isAttached(group: DockGroup): group is DockGroup & { host: string; side: DockSide } {
  return group.mode === 'docked' && group.host !== undefined && group.side !== undefined;
}

function atEdge(group: DockGroup, edge: DockEdge): boolean {
  return group.mode === 'docked' && group.edge === edge && !isAttached(group);
}

function restack(groups: DockGroup[]): DockGroup[] {
  const order = groups
    .filter((group) => group.mode === 'floating')
    .sort((a, b) => a.z - b.z)
    .map((group) => group.id);
  const rank = new Map(order.map((id, index) => [id, index + 1]));
  return groups.map((group) => {
    const z = rank.get(group.id);
    return z === undefined || z === group.z ? group : { ...group, z };
  });
}

export function normalizeLayout(raw: unknown, defaults: DockLayout): DockLayout {
  if (!isRecord(raw) || raw.version !== VERSION || !Array.isArray(raw.groups)) return defaults;
  const known = new Set(defaults.groups.flatMap((group) => group.tabs));
  const placed = new Set<string>();
  const ids = new Set<string>();
  const groups: DockGroup[] = [];

  for (const item of raw.groups.slice(0, MAX_GROUPS)) {
    if (!isRecord(item) || !Array.isArray(item.tabs)) continue;
    const tabs: string[] = [];
    for (const tab of item.tabs.slice(0, known.size * MAX_COPIES)) {
      if (typeof tab !== 'string' || !known.has(baseOf(tab)) || placed.has(tab)) continue;
      tabs.push(tab);
      placed.add(tab);
    }
    const first = tabs[0];
    if (first === undefined) continue;
    const fallback = defaults.groups.find((group) => group.tabs.includes(baseOf(first)));
    if (!fallback) continue;
    const id = typeof item.id === 'string' && ID_PATTERN.test(item.id) && !ids.has(item.id) ? item.id : newGroupId();
    ids.add(id);
    groups.push({
      id,
      tabs,
      active: typeof item.active === 'string' && tabs.includes(item.active) ? item.active : first,
      mode: item.mode === 'floating' || item.mode === 'docked' ? item.mode : fallback.mode,
      edge: isEdge(item.edge) ? item.edge : fallback.edge,
      col: bounded(item.col, fallback.col, 0, MAX_COLS - 1),
      width: bounded(item.width, fallback.width, DOCK_LIMITS.minWidth, DOCK_LIMITS.maxWidth),
      height: bounded(item.height, fallback.height, DOCK_LIMITS.minHeight, DOCK_LIMITS.maxHeight),
      share: typeof item.share === 'number' && Number.isFinite(item.share) ? Math.min(SHARE_MAX, Math.max(SHARE_MIN, item.share)) : 1,
      span: typeof item.span === 'number' && Number.isFinite(item.span) ? Math.min(SHARE_MAX, Math.max(SHARE_MIN, item.span)) : 1,
      rect: readRect(item.rect, fallback.rect),
      z: bounded(item.z, 1, 1, COORD),
      ...(typeof item.host === 'string' && known.has(baseOf(item.host)) && isSide(item.side) ? { host: item.host, side: item.side } : {}),
    });
  }

  for (const fallback of defaults.groups) {
    const missing = fallback.tabs.filter((tab) => !placed.has(tab));
    const first = missing[0];
    if (first === undefined) continue;
    const id = ids.has(fallback.id) ? newGroupId() : fallback.id;
    ids.add(id);
    groups.push({ ...fallback, id, tabs: missing, active: missing.includes(fallback.active) ? fallback.active : first });
  }

  const pinned = Array.isArray(raw.pinned)
    ? [...new Set(raw.pinned.filter((id): id is string => typeof id === 'string' && known.has(baseOf(id))))]
    : defaults.pinned;

  return { groups: restack(groups), pinned, collapsed: [] };
}

export function isCenter(group: DockGroup): boolean {
  return atEdge(group, 'center');
}

function topZ(groups: DockGroup[]): number {
  return groups.reduce((max, group) => (group.mode === 'floating' ? Math.max(max, group.z) : max), 0) + 1;
}

function isTop(groups: DockGroup[], target: DockGroup): boolean {
  return groups.every((group) => group === target || group.mode !== 'floating' || group.z < target.z);
}

function patch(layout: DockLayout, id: string, change: (group: DockGroup) => DockGroup): DockLayout {
  let changed = false;
  const groups = layout.groups.map((group) => {
    if (group.id !== id) return group;
    const next = change(group);
    if (next !== group) changed = true;
    return next;
  });
  return changed ? { ...layout, groups } : layout;
}

function withoutTabs(group: DockGroup, moved: string[]): DockGroup | null {
  const tabs = group.tabs.filter((tab) => !moved.includes(tab));
  const first = tabs[0];
  if (first === undefined) return null;
  if (tabs.length === group.tabs.length) return group;
  return { ...group, tabs, active: tabs.includes(group.active) ? group.active : first };
}

function insertAt(tabs: string[], moved: string[], before: string | null): string[] {
  const at = before === null ? -1 : tabs.indexOf(before);
  return at < 0 ? [...tabs, ...moved] : [...tabs.slice(0, at), ...moved, ...tabs.slice(at)];
}

function rehost(layout: DockLayout, source: DockSource, target: DockTarget): DockLayout {
  const holder = (tab: string) => layout.groups.find((group) => group.tabs.includes(tab));
  const from = 'group' in source ? layout.groups.find((group) => group.id === source.group) : holder(source.window);
  if (!from) return layout;
  const moved = 'group' in source ? from.tabs : [source.window];
  const stay = from.tabs.find((tab) => !moved.includes(tab));
  const move = (host: string | undefined, side?: DockSide): DockLayout => ({
    ...layout,
    groups: layout.groups.map((group) => (group.host !== undefined && group.id !== from.id && moved.includes(group.host) ? { ...group, host, side: side ?? group.side } : group)),
  });
  if (isAttached(from) && stay !== undefined) return move(stay);
  if (target.kind !== 'attach') return layout;
  const seen = new Set<string>();
  let tab: string | undefined = target.host;
  while (tab !== undefined && !moved.includes(tab) && !seen.has(tab)) {
    seen.add(tab);
    const at = holder(tab);
    tab = at && isAttached(at) ? at.host : undefined;
  }
  if (tab === undefined || !moved.includes(tab)) return layout;
  if (isAttached(from)) return move(from.host, from.side);
  return move(stay ?? layout.groups.find((group) => isCenter(group) && group.id !== from.id)?.tabs[0]);
}

function drop(layout: DockLayout, source: DockSource, target: DockTarget): DockLayout {
  const from = 'group' in source
    ? layout.groups.find((group) => group.id === source.group)
    : layout.groups.find((group) => group.tabs.includes(source.window));
  if (!from) return layout;
  const lead = 'group' in source ? from.active : source.window;
  const whole = 'group' in source || from.tabs.length === 1;
  const moved = whole ? from.tabs : [lead];
  const z = topZ(layout.groups);

  if (target.kind === 'group') {
    const into = layout.groups.find((group) => group.id === target.group);
    if (!into) return layout;
    if (into.id === from.id) {
      if (whole || target.before === lead) return layout;
      const tabs = insertAt(from.tabs.filter((tab) => tab !== lead), [lead], target.before);
      return patch(layout, from.id, (group) => ({ ...group, tabs, active: lead }));
    }
    const groups = layout.groups.flatMap((group): DockGroup[] => {
      if (group.id === into.id) {
        return [{ ...group, tabs: insertAt(group.tabs, moved, target.before), active: lead, z: group.mode === 'floating' ? z : group.z }];
      }
      const rest = withoutTabs(group, moved);
      return rest ? [rest] : [];
    });
    return { ...layout, groups };
  }

  const others = target.kind === 'edge'
    ? layout.groups.filter((group) => atEdge(group, target.edge) && group.id !== from.id)
    : [];
  const column = target.kind !== 'edge' || target.edge === 'bottom'
    ? 0
    : Math.min(MAX_COLS - 1, target.col ?? (others.length === 0 ? 0 : Math.max(...others.map((group) => group.col)) + 1));
  const fresh = target.kind === 'edge' && !!target.newCol;
  const neighbour = fresh ? undefined : others.find((group) => group.col === column);
  const place: Partial<DockGroup> = target.kind === 'edge'
    ? { mode: 'docked', edge: target.edge, host: undefined, side: undefined, col: column, share: 1, span: neighbour?.span ?? 1, ...(neighbour ? { width: neighbour.width, height: neighbour.height } : {}) }
    : target.kind === 'attach'
      ? { mode: 'docked', edge: target.side === 'top' ? 'bottom' : target.side, host: target.host, side: target.side, col: 0, share: 1, span: 1 }
      : { mode: 'floating', rect: target.rect, z };
  const shift = (groups: DockGroup[]): DockGroup[] => (!fresh || target.kind !== 'edge'
    ? groups
    : groups.map((group) => (atEdge(group, target.edge) && group.id !== from.id && group.col >= column ? { ...group, col: group.col + 1 } : group)));
  const before = target.kind === 'float' ? null : target.before ?? null;

  const arrange = (groups: DockGroup[], added: DockGroup): DockGroup[] => {
    const at = before === null ? -1 : groups.findIndex((group) => group.id === before);
    return at < 0 ? [...groups, added] : [...groups.slice(0, at), added, ...groups.slice(at)];
  };

  if (whole) {
    const updated: DockGroup = { ...from, ...place, active: lead };
    return { ...layout, groups: arrange(shift(layout.groups.filter((group) => group.id !== from.id)), updated) };
  }

  const created: DockGroup = { ...from, ...place, id: newGroupId(), tabs: [lead], active: lead };
  const groups = layout.groups.flatMap((group): DockGroup[] => {
    if (group.id !== from.id) return [group];
    const rest = withoutTabs(group, [lead]);
    return rest ? [rest] : [];
  });
  return { ...layout, groups: arrange(shift(groups), created) };
}

function duplicate(layout: DockLayout, id: string): DockLayout {
  const from = layout.groups.find((group) => group.tabs.includes(id));
  if (!from) return layout;
  const base = baseOf(id);
  const taken = new Set(layout.groups.flatMap((group) => group.tabs));
  let copy: string | null = null;
  for (let index = 2; index <= MAX_COPIES && copy === null; index += 1) if (!taken.has(`${base}~${index}`)) copy = `${base}~${index}`;
  if (copy === null) return layout;
  const center = isCenter(from);
  const created: DockGroup = {
    ...from,
    id: newGroupId(),
    tabs: [copy],
    active: copy,
    col: center ? from.col + 1 : from.col,
    rect: { ...from.rect, x: from.rect.x + 28, y: from.rect.y + 28 },
    z: topZ(layout.groups),
  };
  const groups = layout.groups.flatMap((group) => {
    const moved = center && isCenter(group) && group.col > from.col ? { ...group, col: group.col + 1 } : group;
    return group.id === from.id ? [moved, created] : [moved];
  });
  return compactColumns({ ...layout, groups, pinned: layout.pinned.includes(id) ? [...layout.pinned, copy] : layout.pinned });
}

function remove(layout: DockLayout, id: string): DockLayout {
  const base = baseOf(id);
  const heir = id === base ? copiesIn(layout, id)[0] : undefined;
  if (id === base && heir === undefined) return layout;
  const rename = (tab: string) => (tab === heir ? base : tab);
  const groups = layout.groups.flatMap((group): DockGroup[] => {
    const rest = withoutTabs(group, [id]);
    if (!rest) return [];
    const host = rest.host === id || rest.host === heir ? base : rest.host;
    return [{ ...rest, tabs: rest.tabs.map(rename), active: rename(rest.active), ...(host === undefined ? {} : { host }) }];
  });
  return compactColumns({ ...layout, groups, pinned: layout.pinned.filter((tab) => tab !== id).map(rename) });
}

function compactColumns(layout: DockLayout): DockLayout {
  let changed = false;
  const groups = layout.groups.map((group) => ({ ...group }));
  for (const edge of EDGES) {
    const docked = groups.filter((group) => atEdge(group, edge));
    const order = [...new Set(docked.map((group) => group.col))].sort((a, b) => a - b).slice(0, MAX_COLS);
    for (const group of docked) {
      const at = order.indexOf(group.col);
      const col = at < 0 ? order.length - 1 : at;
      if (col !== group.col) {
        group.col = col;
        changed = true;
      }
    }
  }
  return changed ? { ...layout, groups } : layout;
}

function sameRect(a: DockRect, b: DockRect): boolean {
  return a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;
}

export function reduceLayout(layout: DockLayout, action: DockAction): DockLayout {
  switch (action.type) {
    case 'activate': {
      const group = layout.groups.find((candidate) => candidate.tabs.includes(action.id));
      if (!group) return layout;
      const z = group.mode === 'floating' && !isTop(layout.groups, group) ? topZ(layout.groups) : group.z;
      const expanded = layout.collapsed.includes(group.id);
      const base = expanded ? { ...layout, collapsed: layout.collapsed.filter((id) => id !== group.id) } : layout;
      const next = group.active === action.id && z === group.z ? base : patch(base, group.id, (current) => ({ ...current, active: action.id, z }));
      const home = action.reveal ? chainOf(layout, group).root : null;
      return home ? reduceLayout(next, { type: 'activate', id: home.tab }) : next;
    }
    case 'focus': {
      const group = layout.groups.find((candidate) => candidate.id === action.group);
      if (!group || group.mode !== 'floating' || isTop(layout.groups, group)) return layout;
      const z = topZ(layout.groups);
      return patch(layout, group.id, (current) => ({ ...current, z }));
    }
    case 'collapse': {
      const targets = layout.groups
        .filter((group) => {
          const hit = group.tabs.filter((id) => action.ids.includes(baseOf(id)));
          return !isCenter(group) && !isAttached(group) && hit.length > 0 && !hit.some((id) => layout.pinned.includes(id)) && !layout.collapsed.includes(group.id);
        })
        .map((group) => group.id);
      return targets.length === 0 ? layout : { ...layout, collapsed: [...layout.collapsed, ...targets] };
    }
    case 'toggleAll': {
      const targets = layout.groups.filter((group) => !isCenter(group) && group.tabs.some((id) => action.ids.includes(baseOf(id)))).map((group) => group.id);
      if (targets.length === 0) return layout;
      const anyCollapsed = targets.some((id) => layout.collapsed.includes(id));
      const collapsed = anyCollapsed
        ? layout.collapsed.filter((id) => !targets.includes(id))
        : [...layout.collapsed, ...targets];
      return { ...layout, collapsed };
    }
    case 'toggleCollapse': {
      if (!layout.groups.some((group) => group.id === action.group && !isCenter(group))) return layout;
      const collapsed = layout.collapsed.includes(action.group)
        ? layout.collapsed.filter((id) => id !== action.group)
        : [...layout.collapsed, action.group];
      return { ...layout, collapsed };
    }
    case 'pin': {
      const pinned = layout.pinned.includes(action.id)
        ? layout.pinned.filter((id) => id !== action.id)
        : [...layout.pinned, action.id];
      return { ...layout, pinned };
    }
    case 'rect':
      return patch(layout, action.group, (group) => (sameRect(group.rect, action.rect) ? group : { ...group, rect: action.rect }));
    case 'size': {
      const target = layout.groups.find((group) => group.id === action.group);
      if (!target) return layout;
      const edge = target.edge;
      const attached = isAttached(target);
      const horizontal = edge === 'bottom';
      const value = horizontal
        ? bounded(action.size, target.height, DOCK_LIMITS.minHeight, DOCK_LIMITS.maxHeight)
        : bounded(action.size, target.width, DOCK_LIMITS.minWidth, DOCK_LIMITS.maxWidth);
      if (value === (horizontal ? target.height : target.width)) return layout;
      return {
        ...layout,
        groups: layout.groups.map((group) => {
          if (attached ? group.id !== target.id : !atEdge(group, edge) || group.col !== target.col) return group;
          return horizontal ? { ...group, height: value } : { ...group, width: value };
        }),
      };
    }
    case 'split': {
      const a = layout.groups.find((group) => group.id === action.a);
      const b = layout.groups.find((group) => group.id === action.b);
      if (!a || !b) return layout;
      const sum = a.share + b.share;
      const first = Math.min(sum - SHARE_MIN, Math.max(SHARE_MIN, action.share));
      if (first === a.share) return layout;
      return {
        ...layout,
        groups: layout.groups.map((group) => (group.id === a.id ? { ...group, share: first } : group.id === b.id ? { ...group, share: sum - first } : group)),
      };
    }
    case 'span': {
      const spanOf = (col: number) => layout.groups.find((group) => atEdge(group, action.edge) && group.col === col)?.span;
      const a = spanOf(action.a);
      const b = spanOf(action.b);
      if (a === undefined || b === undefined) return layout;
      const sum = a + b;
      const first = Math.min(sum - SHARE_MIN, Math.max(SHARE_MIN, action.share));
      if (first === a) return layout;
      return {
        ...layout,
        groups: layout.groups.map((group) => {
          if (!atEdge(group, action.edge)) return group;
          if (group.col === action.a) return { ...group, span: first };
          if (group.col === action.b) return { ...group, span: sum - first };
          return group;
        }),
      };
    }
    case 'drop':
      return compactColumns(drop(rehost(layout, action.source, action.target), action.source, action.target));
    case 'duplicate':
      return duplicate(layout, action.id);
    case 'remove':
      return remove(layout, action.id);
    case 'reset':
      return layout;
  }
}

export function visibleTabs(group: DockGroup, open: ReadonlySet<string>): { tabs: string[]; active: string | null } {
  const tabs = group.tabs.filter((tab) => open.has(tab));
  return { tabs, active: tabs.includes(group.active) ? group.active : (tabs[0] ?? null) };
}

export interface DockHome {
  group: DockGroup;
  tab: string;
}

function chainOf(layout: DockLayout, group: DockGroup): { parents: DockGroup[]; root: DockHome | null } {
  const parents: DockGroup[] = [];
  const seen = new Set([group.id]);
  let at = group;
  while (isAttached(at)) {
    const tab: string = at.host;
    const holder = layout.groups.find((candidate) => candidate.tabs.includes(tab));
    if (!holder) return { parents, root: null };
    if (seen.has(holder.id)) return { parents: [], root: null };
    if (!isAttached(holder)) return { parents, root: { group: holder, tab } };
    seen.add(holder.id);
    parents.push(holder);
    at = holder;
  }
  return { parents, root: null };
}

export function homeOf(layout: DockLayout, open: ReadonlySet<string>, group: DockGroup): { parents: DockGroup[]; root: DockHome | null } {
  const { parents, root } = chainOf(layout, group);
  if (root && open.has(root.tab)) return { parents, root };
  for (const candidate of layout.groups) {
    if (!isCenter(candidate)) continue;
    const { active } = visibleTabs(candidate, open);
    if (active) return { parents, root: { group: candidate, tab: active } };
  }
  return { parents, root: null };
}

export function isShown(layout: DockLayout, opened: ReadonlySet<string>, id: string): boolean {
  const open = withCopies(layout, opened);
  const group = layout.groups.find((candidate) => candidate.tabs.includes(id));
  if (!group || visibleTabs(group, open).active !== id) return false;
  if (!isCenter(group) && layout.collapsed.includes(group.id)) return false;
  if (!isAttached(group)) return true;
  const { root } = homeOf(layout, open, group);
  return !root || isShown(layout, open, root.tab);
}

export interface DockStore {
  getState: () => DockLayout;
  dispatch: (action: DockAction) => void;
  subscribe: (listener: () => void) => () => void;
}

function readLayout(key: string, defaults: DockLayout): DockLayout {
  try {
    const raw = localStorage.getItem(key);
    if (!raw || raw.length > MAX_STORED) return defaults;
    return normalizeLayout(JSON.parse(raw), defaults);
  } catch {
    return defaults;
  }
}

function writeLayout(key: string, layout: DockLayout) {
  try {
    localStorage.setItem(key, JSON.stringify({ version: VERSION, groups: layout.groups, pinned: layout.pinned }));
  } catch {
    return;
  }
}

export function createDockStore(defaults: DockLayout, key: string): DockStore {
  let state = readLayout(key, defaults);
  let timer: number | undefined;
  const listeners = new Set<() => void>();
  return {
    getState: () => state,
    dispatch(action) {
      const next = action.type === 'reset' ? defaults : reduceLayout(state, action);
      if (next === state) return;
      state = next;
      for (const listener of listeners) listener();
      window.clearTimeout(timer);
      timer = window.setTimeout(() => writeLayout(key, state), 250);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export function useDockStore<T>(store: DockStore, select: (layout: DockLayout) => T): T {
  return useSyncExternalStore(store.subscribe, () => select(store.getState()));
}
