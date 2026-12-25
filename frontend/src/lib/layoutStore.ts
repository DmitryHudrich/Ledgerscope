import { useEffect, useRef } from 'react';
import type { NodePosition } from '../graph/model';
import type { SavedPosition } from './canvasDocument';

const KEY = 'ledgerscope:layouts:v1';
const MAX_LAYOUTS = 24;
const WRITE_MS = 1500;

interface StoredLayout {
  at: number;
  positions: Record<string, SavedPosition>;
}

interface Movable {
  x?: number;
  y?: number;
  fx?: number | null;
  fy?: number | null;
}

function readAll(): Record<string, StoredLayout> {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    return typeof raw === 'object' && raw !== null ? (raw as Record<string, StoredLayout>) : {};
  } catch {
    return {};
  }
}

export function readLayout(scope: string): { at: number; positions: Map<string, SavedPosition> } | null {
  const stored = readAll()[scope];
  if (!stored || typeof stored.positions !== 'object' || stored.positions === null) return null;
  const positions = new Map<string, SavedPosition>();
  for (const [id, position] of Object.entries(stored.positions)) {
    if (position && Number.isFinite(position.x) && Number.isFinite(position.y)) {
      positions.set(id, { x: position.x, y: position.y, pinned: position.pinned === true });
    }
  }
  return { at: Number(stored.at) || 0, positions };
}

export function restoredPositions(saved: ReadonlyMap<string, SavedPosition>): Map<string, NodePosition> {
  const out = new Map<string, NodePosition>();
  for (const [id, { x, y, pinned }] of saved) out.set(id, { x, y, vx: 0, vy: 0, fx: pinned ? x : null, fy: pinned ? y : null });
  return out;
}

export function clearLayout(scope: string): void {
  const all = readAll();
  delete all[scope];
  writeAll(all);
}

function writeAll(all: Record<string, StoredLayout>): void {
  const newest = Object.entries(all).sort((a, b) => b[1].at - a[1].at).slice(0, MAX_LAYOUTS);
  while (newest.length > 0) {
    try {
      localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest)));
      return;
    } catch {
      newest.pop();
    }
  }
}

function snapshot(nodes: Iterable<[string, Movable]>): Record<string, SavedPosition> {
  const out: Record<string, SavedPosition> = {};
  for (const [id, node] of nodes) {
    if (!Number.isFinite(node.x) || !Number.isFinite(node.y)) continue;
    const x = Math.round(Number(node.x) * 10) / 10;
    const y = Math.round(Number(node.y) * 10) / 10;
    out[id] = node.fx === null || node.fx === undefined ? { x, y } : { x, y, pinned: true };
  }
  return out;
}

export function useLayoutWriter(collect: () => Array<{ scope: string; nodes: Iterable<[string, Movable]> }>): void {
  const latest = useRef(collect);
  latest.current = collect;
  const written = useRef(new Map<string, string>());

  useEffect(() => {
    const flush = () => {
      for (const { scope, nodes } of latest.current()) {
        const positions = snapshot(nodes);
        if (Object.keys(positions).length === 0) continue;
        const print = JSON.stringify(positions);
        const known = written.current.get(scope);
        written.current.set(scope, print);
        if (known === undefined || known === print) continue;
        writeAll({ ...readAll(), [scope]: { at: Date.now(), positions: { ...readAll()[scope]?.positions, ...positions } } });
      }
    };
    const timer = window.setInterval(flush, WRITE_MS);
    window.addEventListener('pagehide', flush);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('pagehide', flush);
      flush();
    };
  }, []);
}
