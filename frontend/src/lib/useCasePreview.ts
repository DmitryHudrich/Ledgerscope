import { useEffect, useState, type RefObject } from 'react';

import { caseApi, type CanvasPreview } from '../api/cases';
import { layoutMap, mapLinks, type CaseMapLayout, type MapLink } from './caseMap';

export interface CasePreviewData {
  previews: CanvasPreview[];
  links: MapLink[];
  layout: CaseMapLayout;
  common: number;
}

const known = new Map<string, CasePreviewData>();
const loading = new Map<string, Promise<CasePreviewData>>();

function load(key: string, id: string): Promise<CasePreviewData> {
  const running = loading.get(key);
  if (running) return running;
  const started = Promise.all([caseApi.previews(id), caseApi.shared(id)])
    .then(([previews, shared]) => {
      const links = mapLinks(new Map(shared.map((item) => [item.address, item.canvas_ids])));
      const data = { previews, links, layout: layoutMap(previews.map((item) => item.canvas_id), links), common: shared.length };
      known.set(key, data);
      return data;
    })
    .finally(() => loading.delete(key));
  loading.set(key, started);
  return started;
}

export function useSeen(target: RefObject<Element | null>): boolean {
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const element = target.current;
    if (!element || seen) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) setSeen(true);
    }, { rootMargin: '160px' });
    observer.observe(element);
    return () => observer.disconnect();
  }, [seen, target]);
  return seen;
}

export function useCasePreview(userId: string, id: string, wanted: boolean): { data: CasePreviewData | null; failed: boolean } {
  const key = `${userId}:${id}`;
  const [state, setState] = useState<{ key: string; data: CasePreviewData | null; failed: boolean }>({ key, data: known.get(key) ?? null, failed: false });
  useEffect(() => {
    if (!wanted) return;
    let alive = true;
    load(key, id)
      .then((data) => alive && setState({ key, data, failed: false }))
      .catch(() => alive && setState({ key, data: known.get(key) ?? null, failed: true }));
    return () => {
      alive = false;
    };
  }, [id, key, wanted]);
  return state.key === key ? state : { data: known.get(key) ?? null, failed: false };
}
