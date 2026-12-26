import type { GraphResponse, GraphRoot, GraphScope } from '../api/types';
import type { Annotation } from '../graph/annotations';
import type { GraphFilters, NodePosition } from '../graph/model';
import type { BlockSpan } from './blockRange';
import type { FocusSettings } from './focus';
import type { GraphGroup } from './groups';

const MAX_STEPS = 100;
const MAX_GRAPHS = 12;
const MAX_POSITIONS = 300_000;
const MERGE_MS = 800;

export interface CanvasSnapshot {
  chainId: number | null;
  scope: GraphScope;
  roots: GraphRoot[];
  ranges: BlockSpan[];
  activeRange: number;
  filters: GraphFilters;
  removed: Set<string>;
  hiddenTxs: Set<string>;
  hiddenEntities: Set<string>;
  groups: GraphGroup[];
  marked: { nodes: Set<string>; links: Set<string> };
  dimmed: Set<string>;
  focus: FocusSettings;
  path: string[];
  kept: string[];
  annotations: Annotation[];
  response: GraphResponse | null;
  trace: GraphResponse | null;
}

export interface LayoutSnapshot {
  nodes: Map<string, NodePosition>;
  entities: Map<string, NodePosition>;
}

export interface NodePlace {
  x: number;
  y: number;
  fx: number | null;
  fy: number | null;
}

export interface NodeMove<Canvas extends string = string> {
  canvas: Canvas;
  before: Map<string, NodePlace>;
  after: Map<string, NodePlace>;
}

export interface LoadRun {
  quiet: boolean;
}

type Key = Exclude<keyof CanvasSnapshot, 'chainId' | 'activeRange'>;

interface StateStep {
  kind: 'state';
  id: number;
  at: number;
  sign: string | null;
  structural: boolean;
  before: CanvasSnapshot;
  layout: LayoutSnapshot | null;
}

interface MoveStep<Canvas extends string> {
  kind: 'move';
  id: number;
  moves: NodeMove<Canvas>[];
}

type Step<Canvas extends string> = StateStep | MoveStep<Canvas>;

export type Travel<Canvas extends string> =
  | { kind: 'state'; target: CanvasSnapshot; layout: LayoutSnapshot | null; abort: boolean }
  | { kind: 'move'; moves: Array<{ canvas: Canvas; places: Map<string, NodePlace> }> };

const KEYS: Key[] = [
  'scope', 'roots', 'ranges', 'filters', 'removed', 'hiddenTxs', 'hiddenEntities', 'groups',
  'marked', 'dimmed', 'focus', 'path', 'kept', 'annotations', 'response', 'trace',
];
const STRUCTURAL = new Set<Key>(['filters', 'removed', 'hiddenTxs', 'hiddenEntities', 'path', 'response', 'trace']);

const lineage = new WeakMap<object, object>();

function originOf(value: object): object {
  return lineage.get(value) ?? value;
}

export function inherit<T extends object>(source: object, next: T): T {
  if (next !== source) lineage.set(next, originOf(source));
  return next;
}

function sameOrigin(a: object | null, b: object | null): boolean {
  return a === b || (a !== null && b !== null && originOf(a) === originOf(b));
}

function sameSet(a: Set<string>, b: Set<string>): boolean {
  return a === b || (a.size === b.size && [...a].every((item) => b.has(item)));
}

function sameJson(a: unknown, b: unknown): boolean {
  return a === b || JSON.stringify(a) === JSON.stringify(b);
}

function unchanged(key: Key, a: CanvasSnapshot, b: CanvasSnapshot): boolean {
  switch (key) {
    case 'removed':
    case 'hiddenTxs':
    case 'hiddenEntities':
    case 'dimmed':
      return sameSet(a[key], b[key]);
    case 'marked':
      return a.marked === b.marked || (sameSet(a.marked.nodes, b.marked.nodes) && sameSet(a.marked.links, b.marked.links));
    case 'response':
    case 'trace':
      return sameOrigin(a[key], b[key]);
    case 'ranges':
      return sameOrigin(a.ranges, b.ranges) || sameJson(a.ranges, b.ranges);
    case 'annotations':
      return a.annotations === b.annotations;
    default:
      return sameJson(a[key], b[key]);
  }
}

function hiddenByGroups(groups: GraphGroup[]): string {
  return JSON.stringify(groups.filter((group) => group.hidden).map((group) => [group.nodes, group.txs]));
}

function signature(keys: Key[], before: CanvasSnapshot, after: CanvasSnapshot): string | null {
  if (keys.length !== 1) return null;
  switch (keys[0]) {
    case 'filters': {
      const fields = new Set([...Object.keys(before.filters), ...Object.keys(after.filters)]) as Set<keyof GraphFilters>;
      return `filters:${[...fields].filter((field) => !sameJson(before.filters[field], after.filters[field])).sort().join()}`;
    }
    case 'focus':
      return 'focus';
    case 'ranges':
      return before.ranges.length === after.ranges.length ? `ranges:${after.ranges.length}` : null;
    case 'roots': {
      const addresses = after.roots.map((root) => root.address).join();
      return before.roots.map((root) => root.address).join() === addresses ? `roots:${addresses}` : null;
    }
    case 'groups': {
      const shape = (groups: GraphGroup[]) => JSON.stringify(groups.map((group) => [group.id, group.hidden, group.nodes, group.txs]));
      return shape(before.groups) === shape(after.groups) ? `groups:${after.groups.map((group) => group.id).join()}` : null;
    }
    default:
      return null;
  }
}

export class CanvasHistory<Canvas extends string = string> {
  private undoSteps: Step<Canvas>[] = [];
  private redoSteps: Step<Canvas>[] = [];
  private last: CanvasSnapshot | null = null;
  private expected: GraphGroup[] | null = null;
  private arrival: { payload: GraphResponse | null } | null = null;
  private load: { run: LoadRun | null; owner: number | null; quiet: boolean } = { run: null, owner: null, quiet: false };
  private serial = 0;
  private openMove: MoveStep<Canvas> | null = null;

  rebase(groups: GraphGroup[]): void {
    this.expected = groups;
    this.clear();
  }

  arrive(payload: GraphResponse | null): void {
    this.arrival = { payload };
  }

  observe(next: CanvasSnapshot, run: LoadRun | null, layout: () => LayoutSnapshot, now: number): void {
    const launched = run !== this.load.run;
    if (launched) this.load = { run, owner: null, quiet: run?.quiet ?? false };
    if (this.expected && this.expected !== next.groups) return;
    const last = this.last;
    if (this.expected || !last || last.chainId !== next.chainId) {
      this.expected = null;
      this.clear();
      this.last = next;
      return;
    }

    let before = last;
    if (this.arrival && !sameOrigin(last.response, next.response) && sameOrigin(this.arrival.payload, next.response)) {
      this.arrival = null;
      if (this.load.quiet || this.load.owner !== null) {
        this.adopt(last.response, next.response);
        before = { ...last, response: next.response };
      }
    }

    const keys = KEYS.filter((key) => !unchanged(key, before, next));
    this.last = next;
    if (keys.length === 0) return;

    const sign = launched ? null : signature(keys, before, next);
    const top = this.undoSteps[this.undoSteps.length - 1];
    if (sign !== null && top?.kind === 'state' && top.sign === sign && now - top.at < MERGE_MS && this.redoSteps.length === 0) {
      top.at = now;
      return;
    }
    const structural = keys.some((key) => STRUCTURAL.has(key)) || hiddenByGroups(before.groups) !== hiddenByGroups(next.groups);
    const id = (this.serial += 1);
    this.push({ kind: 'state', id, at: now, sign, structural, before, layout: structural ? layout() : null });
    if (launched && !this.load.quiet) this.load.owner = id;
  }

  moved(move: NodeMove<Canvas>): void {
    if (move.before.size === 0) return;
    if (this.openMove) {
      this.openMove.moves.push(move);
      return;
    }
    const step: MoveStep<Canvas> = { kind: 'move', id: (this.serial += 1), moves: [move] };
    this.openMove = step;
    queueMicrotask(() => {
      if (this.openMove === step) this.openMove = null;
    });
    this.push(step);
  }

  relabel(update: (graph: GraphResponse) => GraphResponse): void {
    const known = new Map<GraphResponse, GraphResponse>();
    const apply = (graph: GraphResponse | null) => {
      if (!graph) return null;
      const ready = known.get(graph);
      if (ready) return ready;
      const next = inherit(graph, update(graph));
      known.set(graph, next);
      return next;
    };
    this.rewrite((state) => ({ ...state, response: apply(state.response), trace: apply(state.trace) }));
  }

  undo(layout: () => LayoutSnapshot): Travel<Canvas> | null {
    return this.travel(this.undoSteps, this.redoSteps, layout);
  }

  redo(layout: () => LayoutSnapshot): Travel<Canvas> | null {
    return this.travel(this.redoSteps, this.undoSteps, layout);
  }

  private travel(from: Step<Canvas>[], to: Step<Canvas>[], layout: () => LayoutSnapshot): Travel<Canvas> | null {
    if (this.expected || !this.last) return null;
    const step = from.pop();
    if (!step) return null;
    this.openMove = null;
    if (step.kind === 'move') {
      to.push({ ...step, moves: step.moves.map((move) => ({ canvas: move.canvas, before: move.after, after: move.before })) });
      return { kind: 'move', moves: step.moves.map((move) => ({ canvas: move.canvas, places: move.before })) };
    }
    to.push({ ...step, sign: null, before: this.last, layout: step.structural ? layout() : null });
    this.last = step.before;
    const abort = from === this.undoSteps && this.load.owner === step.id;
    if (abort) this.load.owner = null;
    return { kind: 'state', target: step.before, layout: step.layout, abort };
  }

  private adopt(old: GraphResponse | null, next: GraphResponse | null): void {
    const { owner, quiet } = this.load;
    for (const step of [...this.undoSteps, ...this.redoSteps]) {
      if (step.kind !== 'state' || (!quiet && owner !== null && step.id <= owner)) continue;
      if (sameOrigin(step.before.response, old)) step.before = { ...step.before, response: next };
    }
  }

  private rewrite(change: (state: CanvasSnapshot) => CanvasSnapshot): void {
    for (const step of [...this.undoSteps, ...this.redoSteps]) if (step.kind === 'state') step.before = change(step.before);
    if (this.last) this.last = change(this.last);
  }

  private push(step: Step<Canvas>): void {
    this.redoSteps = [];
    this.undoSteps.push(step);
    while (this.undoSteps.length > 1 && this.heavy()) this.undoSteps.shift();
  }

  private heavy(): boolean {
    if (this.undoSteps.length > MAX_STEPS) return true;
    const graphs = new Set<object>();
    let positions = 0;
    for (const step of this.undoSteps) {
      if (step.kind !== 'state') continue;
      if (step.before.response) graphs.add(step.before.response);
      if (step.before.trace) graphs.add(step.before.trace);
      if (step.layout) positions += step.layout.nodes.size + step.layout.entities.size;
    }
    return graphs.size > MAX_GRAPHS || positions > MAX_POSITIONS;
  }

  private clear(): void {
    this.undoSteps = [];
    this.redoSteps = [];
    this.arrival = null;
    this.load.owner = null;
    this.openMove = null;
  }
}
