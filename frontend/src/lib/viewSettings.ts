export type StoredDisplayMode = 'addresses' | 'entities';
export type StoredLabelMode = 'auto' | 'all' | 'none';

export interface ViewSettings {
  displayMode: StoredDisplayMode;
  timeline: boolean;
  entitiesView: boolean;
  graphView: boolean;
  blockStripes: boolean;
  blockNumbers: boolean;
  blockFull: boolean;
  blockUniform: boolean;
  labelMode: StoredLabelMode;
  showFlow: boolean;
  showTransfers: boolean;
  showTaint: boolean;
  autoFetchLabels: boolean;
  showEntityLinks: boolean;
}

const KEY = 'ledgerscope:view-settings:v1';

const DEFAULTS: ViewSettings = {
  displayMode: 'addresses',
  timeline: false,
  entitiesView: false,
  graphView: true,
  blockStripes: false,
  blockNumbers: false,
  blockFull: false,
  blockUniform: false,
  labelMode: 'auto',
  showFlow: true,
  showTransfers: true,
  showTaint: true,
  autoFetchLabels: true,
  showEntityLinks: true,
};

const DISPLAY_MODES: StoredDisplayMode[] = ['addresses', 'entities'];
const LABEL_MODES: StoredLabelMode[] = ['auto', 'all', 'none'];

export function readViewSettings(): ViewSettings {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof raw !== 'object' || raw === null) return DEFAULTS;
    const record = raw as Record<string, unknown>;
    return {
      displayMode: DISPLAY_MODES.find((mode) => mode === record.displayMode) ?? DEFAULTS.displayMode,
      blockStripes: typeof record.blockStripes === 'boolean' ? record.blockStripes : DEFAULTS.blockStripes,
      blockUniform: typeof record.blockUniform === 'boolean' ? record.blockUniform : DEFAULTS.blockUniform,
      blockFull: typeof record.blockFull === 'boolean' ? record.blockFull : DEFAULTS.blockFull,
      blockNumbers: typeof record.blockNumbers === 'boolean' ? record.blockNumbers : DEFAULTS.blockNumbers,
      entitiesView: typeof record.entitiesView === 'boolean' ? record.entitiesView : record.displayMode === 'registry',
      timeline: typeof record.timeline === 'boolean' ? record.timeline : record.displayMode === 'timeline',
      graphView: typeof record.graphView === 'boolean' ? record.graphView : DEFAULTS.graphView,
      labelMode: LABEL_MODES.find((mode) => mode === record.labelMode) ?? DEFAULTS.labelMode,
      showFlow: typeof record.showFlow === 'boolean' ? record.showFlow : DEFAULTS.showFlow,
      showTransfers: typeof record.showTransfers === 'boolean' ? record.showTransfers : DEFAULTS.showTransfers,
      showTaint: typeof record.showTaint === 'boolean' ? record.showTaint : DEFAULTS.showTaint,
      autoFetchLabels: typeof record.autoFetchLabels === 'boolean' ? record.autoFetchLabels : DEFAULTS.autoFetchLabels,
      showEntityLinks: typeof record.showEntityLinks === 'boolean' ? record.showEntityLinks : DEFAULTS.showEntityLinks,
    };
  } catch {
    return DEFAULTS;
  }
}

export function writeViewSettings(settings: ViewSettings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings));
  } catch {
    return;
  }
}
