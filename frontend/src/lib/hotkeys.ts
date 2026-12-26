export type HotkeyId =
  | 'undo' | 'redo' | 'palette' | 'find' | 'filters-search' | 'help'
  | 'fit' | 'freeze' | 'zoom-in' | 'zoom-out' | 'labels' | 'flow' | 'unpin' | 'mark-selection' | 'theme' | 'panels-toggle'
  | 'tool-select' | 'tool-text' | 'tool-arrow' | 'tool-rectangle' | 'tool-ellipse' | 'tool-pencil'
  | 'panel-addresses' | 'panel-advanced' | 'panel-timeline' | 'panel-filters' | 'panel-groups' | 'panel-legend'
  | 'panel-stats' | 'panel-tls' | 'panel-focus' | 'panel-draw' | 'panel-display'
  | 'monitor' | 'transactions' | 'entity-keep' | 'entity-keep-path'
  | 'export-png' | 'export-json'
  | 'save' | 'snapshot' | 'canvases' | 'case' | 'case-screen'
  | 'entities' | 'claims' | 'registry' | 'labels-mine' | 'teams' | 'rpc' | 'tls-deanon';

export interface Hotkey {
  id: HotkeyId;
  combo: string;
  title: string;
  group: string;
}

export const HOTKEYS: Hotkey[] = [
  { id: 'undo', combo: 'Ctrl+Z', title: 'Undo', group: 'General' },
  { id: 'redo', combo: 'Ctrl+Shift+Z', title: 'Redo', group: 'General' },
  { id: 'palette', combo: 'Ctrl+P', title: 'Command palette', group: 'General' },
  { id: 'find', combo: 'Ctrl+F', title: 'Find a wallet on the canvas', group: 'General' },
  { id: 'filters-search', combo: '/', title: 'Filters, focus the search', group: 'General' },
  { id: 'help', combo: '?', title: 'Keyboard shortcuts', group: 'General' },
  { id: 'panels-toggle', combo: 'Ctrl+B', title: 'Collapse or expand all panels', group: 'General' },
  { id: 'theme', combo: 'Alt+T', title: 'Switch theme', group: 'General' },

  { id: 'fit', combo: 'F', title: 'Fit graph to screen', group: 'View' },
  { id: 'zoom-in', combo: '+', title: 'Zoom in', group: 'View' },
  { id: 'zoom-out', combo: '-', title: 'Zoom out', group: 'View' },
  { id: 'freeze', combo: 'Space', title: 'Freeze or resume layout', group: 'View' },
  { id: 'unpin', combo: 'U', title: 'Unpin dragged nodes', group: 'View' },
  { id: 'mark-selection', combo: 'Shift+H', title: 'Mark or unmark the selection (manual trace)', group: 'View' },
  { id: 'entity-keep', combo: 'Shift+E', title: 'Keep the selected addresses in the entity view', group: 'View' },
  { id: 'entity-keep-path', combo: 'Alt+Shift+E', title: 'Keep the selected addresses and the path to them in the entity view', group: 'View' },
  { id: 'flow', combo: 'W', title: 'Flow animation', group: 'View' },
  { id: 'labels', combo: 'L', title: 'Cycle label mode', group: 'View' },

  { id: 'tool-select', combo: 'V', title: 'Select tool', group: 'Annotate' },
  { id: 'tool-text', combo: 'T', title: 'Text', group: 'Annotate' },
  { id: 'tool-arrow', combo: 'A', title: 'Arrow', group: 'Annotate' },
  { id: 'tool-rectangle', combo: 'R', title: 'Rectangle', group: 'Annotate' },
  { id: 'tool-ellipse', combo: 'O', title: 'Ellipse', group: 'Annotate' },
  { id: 'tool-pencil', combo: 'P', title: 'Pencil', group: 'Annotate' },
  { id: 'panel-draw', combo: 'Shift+D', title: 'Drawing style', group: 'Annotate' },

  { id: 'panel-addresses', combo: 'Shift+A', title: 'Addresses', group: 'Panels' },
  { id: 'panel-advanced', combo: 'Shift+B', title: 'Block range', group: 'Panels' },
  { id: 'panel-timeline', combo: 'Shift+T', title: 'Show blocks', group: 'Panels' },
  { id: 'panel-filters', combo: 'Shift+F', title: 'Filters', group: 'Panels' },
  { id: 'panel-groups', combo: 'Shift+G', title: 'Groups and hidden', group: 'Panels' },
  { id: 'panel-focus', combo: 'Shift+C', title: 'Focus', group: 'Panels' },
  { id: 'panel-display', combo: 'Shift+V', title: 'View settings', group: 'Panels' },
  { id: 'panel-legend', combo: 'Shift+L', title: 'Legend', group: 'Panels' },
  { id: 'panel-stats', combo: 'Shift+S', title: 'Graph stats', group: 'Panels' },
  { id: 'panel-tls', combo: 'Shift+I', title: 'IP links', group: 'Panels' },
  { id: 'transactions', combo: 'Shift+X', title: 'Transactions', group: 'Panels' },
  { id: 'monitor', combo: 'Shift+M', title: 'RPC monitor', group: 'Panels' },

  { id: 'export-png', combo: 'Shift+P', title: 'Export PNG', group: 'Export' },
  { id: 'export-json', combo: 'Shift+J', title: 'Export JSON', group: 'Export' },

  { id: 'save', combo: 'Ctrl+S', title: 'Save canvas', group: 'Canvas' },
  { id: 'snapshot', combo: 'Ctrl+Shift+S', title: 'Snapshot', group: 'Canvas' },
  { id: 'canvases', combo: 'Ctrl+O', title: 'Open canvases', group: 'Canvas' },
  { id: 'case', combo: 'Alt+Shift+K', title: 'Case', group: 'Canvas' },
  { id: 'case-screen', combo: 'Alt+Shift+C', title: 'All cases and the case map', group: 'Canvas' },

  { id: 'entities', combo: 'Alt+Shift+O', title: 'Entities', group: 'Registry' },
  { id: 'claims', combo: 'Alt+Shift+R', title: 'Review queue', group: 'Registry' },
  { id: 'registry', combo: 'Alt+Shift+G', title: 'Registry settings', group: 'Registry' },
  { id: 'labels-mine', combo: 'Alt+Shift+L', title: 'My labels', group: 'Registry' },
  { id: 'teams', combo: 'Alt+Shift+M', title: 'Teams', group: 'Registry' },
  { id: 'rpc', combo: 'Alt+Shift+N', title: 'My RPC nodes', group: 'Network' },
  { id: 'tls-deanon', combo: 'Alt+Shift+D', title: 'TLS deanonymization', group: 'Network' },
];

const BY_ID = new Map(HOTKEYS.map((hotkey) => [hotkey.id, hotkey]));

export function hotkeyLabel(id: HotkeyId): string {
  return BY_ID.get(id)?.combo ?? '';
}

const SYMBOL_KEYS: Record<string, string[]> = {
  '+': ['+', '='],
  '-': ['-', '_'],
  '/': ['/'],
  '?': ['?'],
};

export function matchesCombo(event: KeyboardEvent, combo: string): boolean {
  const plusKey = combo === '+' || combo.endsWith('++');
  const parts = combo.split('+').filter((part) => part !== '');
  const key = plusKey ? '+' : parts[parts.length - 1];
  const mods = new Set(plusKey ? parts : parts.slice(0, -1));
  const ctrl = event.ctrlKey || event.metaKey;
  if (mods.has('Ctrl') !== ctrl || mods.has('Alt') !== event.altKey) return false;
  if (key === 'Space') return event.code === 'Space' && mods.has('Shift') === event.shiftKey;
  if (key.length === 1 && /[A-Z]/.test(key)) return event.code === `Key${key}` && mods.has('Shift') === event.shiftKey;
  const symbols = SYMBOL_KEYS[key];
  return !!symbols && symbols.includes(event.key);
}

export function findHotkey(event: KeyboardEvent, ids: readonly HotkeyId[]): HotkeyId | null {
  for (const id of ids) {
    const hotkey = BY_ID.get(id);
    if (hotkey && matchesCombo(event, hotkey.combo)) return id;
  }
  return null;
}
