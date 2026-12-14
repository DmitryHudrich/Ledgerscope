import { useSyncExternalStore } from 'react';

import { currentCanvasContext, onCanvasContext, type CanvasContext } from '../api/client';

export function useCanvasContext(): CanvasContext | null {
  return useSyncExternalStore(onCanvasContext, currentCanvasContext, () => null);
}
