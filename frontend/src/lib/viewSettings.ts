export type StoredDisplayMode = 'addresses' | 'entities';
export type StoredLabelMode = 'auto' | 'all' | 'none';

export type ViewKind = 'graph' | 'timeline' | 'entities' | 'rawgraph';

export interface PerView {
  labelMode: StoredLabelMode;
  showFlow: boolean;
  showTransfers: boolean;
  showEntityLinks: boolean;
  outlines: boolean;
  entityColors: boolean;
  splitOutlines: boolean;
}

export type ViewsSettings = Record<ViewKind, PerView>;

export interface ViewSettings {
  views: ViewsSettings;
  activeView: ViewKind;
  displayMode: StoredDisplayMode;
  timeline: boolean;
  entitiesView: boolean;
  graphView: boolean;
  blockStripes: boolean;
  blockNumbers: boolean;
  blockFull: boolean;
  blockUniform: boolean;
  showTaint: boolean;
  autoFetchLabels: boolean;
}

const KEY = 'ledgerscope:view-settings:v1';

const BASE: PerView = { labelMode: 'auto', showFlow: true, showTransfers: true, showEntityLinks: true, outlines: false, entityColors: false, splitOutlines: false };

const VIEW_KINDS: ViewKind[] = ['graph', 'timeline', 'entities', 'rawgraph'];

function viewsFrom(legacy: PerView, stored: unknown): ViewsSettings {
  const saved = typeof stored === 'object' && stored !== null ? (stored as Record<string, unknown>) : {};
  const one = (kind: ViewKind): PerView => {
    const fallback = { ...legacy, outlines: kind === 'entities' || legacy.outlines };
    const record = typeof saved[kind] === 'object' && saved[kind] !== null ? (saved[kind] as Record<string, unknown>) : {};
    const flag = (key: Exclude<keyof PerView, 'labelMode'>) => (typeof record[key] === 'boolean' ? (record[key] as boolean) : fallback[key]);
    return {
      labelMode: LABEL_MODES.find((mode) => mode === record.labelMode) ?? fallback.labelMode,
      showFlow: flag('showFlow'),
      showTransfers: flag('showTransfers'),
      showEntityLinks: flag('showEntityLinks'),
      outlines: flag('outlines'),
      entityColors: flag('entityColors'),
      splitOutlines: flag('splitOutlines'),
    };
  };
  return { graph: one('graph'), timeline: one('timeline'), entities: one('entities'), rawgraph: one('rawgraph') };
}

const DEFAULTS: Omit<ViewSettings, 'views'> = {
  activeView: 'graph',
  displayMode: 'addresses',
  timeline: false,
  entitiesView: false,
  graphView: true,
  blockStripes: false,
  blockNumbers: false,
  blockFull: false,
  blockUniform: false,
  showTaint: true,
  autoFetchLabels: true,
};

const DISPLAY_MODES: StoredDisplayMode[] = ['addresses', 'entities'];
const LABEL_MODES: StoredLabelMode[] = ['auto', 'all', 'none'];

export function readViewSettings(outlines: boolean): ViewSettings {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof raw !== 'object' || raw === null) return { ...DEFAULTS, views: viewsFrom({ ...BASE, outlines }, null) };
    const record = raw as Record<string, unknown>;
    const legacy: PerView = {
      labelMode: LABEL_MODES.find((mode) => mode === record.labelMode) ?? BASE.labelMode,
      showFlow: typeof record.showFlow === 'boolean' ? record.showFlow : BASE.showFlow,
      showTransfers: typeof record.showTransfers === 'boolean' ? record.showTransfers : BASE.showTransfers,
      showEntityLinks: typeof record.showEntityLinks === 'boolean' ? record.showEntityLinks : BASE.showEntityLinks,
      outlines,
      entityColors: BASE.entityColors,
      splitOutlines: BASE.splitOutlines,
    };
    return {
      views: viewsFrom(legacy, record.views),
      activeView: VIEW_KINDS.find((kind) => kind === record.activeView) ?? DEFAULTS.activeView,
      displayMode: DISPLAY_MODES.find((mode) => mode === record.displayMode) ?? DEFAULTS.displayMode,
      blockStripes: typeof record.blockStripes === 'boolean' ? record.blockStripes : DEFAULTS.blockStripes,
      blockUniform: typeof record.blockUniform === 'boolean' ? record.blockUniform : DEFAULTS.blockUniform,
      blockFull: typeof record.blockFull === 'boolean' ? record.blockFull : DEFAULTS.blockFull,
      blockNumbers: typeof record.blockNumbers === 'boolean' ? record.blockNumbers : DEFAULTS.blockNumbers,
      entitiesView: typeof record.entitiesView === 'boolean' ? record.entitiesView : record.displayMode === 'registry',
      timeline: typeof record.timeline === 'boolean' ? record.timeline : record.displayMode === 'timeline',
      graphView: typeof record.graphView === 'boolean' ? record.graphView : DEFAULTS.graphView,
      showTaint: typeof record.showTaint === 'boolean' ? record.showTaint : DEFAULTS.showTaint,
      autoFetchLabels: typeof record.autoFetchLabels === 'boolean' ? record.autoFetchLabels : DEFAULTS.autoFetchLabels,
    };
  } catch {
    return { ...DEFAULTS, views: viewsFrom({ ...BASE, outlines }, null) };
  }
}

export function writeViewSettings(settings: ViewSettings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings));
  } catch {
    return;
  }
}
