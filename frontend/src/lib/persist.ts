const KEY = 'ledgerscope.canvas-state';

export interface PersistedCanvasState {
  selected: string[];
  selectedLinks: string[];
  markedNodes: string[];
  markedLinks: string[];
  traceMode: boolean;
}

const EMPTY: PersistedCanvasState = { selected: [], selectedLinks: [], markedNodes: [], markedLinks: [], traceMode: false };

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === 'string') : [];
}

export function readCanvasState(): PersistedCanvasState {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (!raw || typeof raw !== 'object') return EMPTY;
    return {
      selected: strings(raw.selected),
      selectedLinks: strings(raw.selectedLinks),
      markedNodes: strings(raw.markedNodes),
      markedLinks: strings(raw.markedLinks),
      traceMode: raw.traceMode === true,
    };
  } catch {
    return EMPTY;
  }
}

export function writeCanvasState(state: PersistedCanvasState) {
  try {
    localStorage.setItem(KEY, JSON.stringify(state));
  } catch {
    return;
  }
}
