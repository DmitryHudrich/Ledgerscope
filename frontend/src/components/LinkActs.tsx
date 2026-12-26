import { linkActs } from '../api/edges';
import type { GraphEdge } from '../api/types';
import { formatCount } from '../lib/format';

export function LinkActs({ edges, limit = Infinity }: { edges: readonly GraphEdge[]; limit?: number }) {
  const acts = linkActs(edges);
  return (
    <>
      {acts.slice(0, limit).map((act) => (
        <div key={act.key}>
          <dt><span>{act.title}</span>{act.detail && <span data-no-i18n> · {act.detail}</span>}</dt>
          <dd>
            <span>{formatCount(act.count)}</span>
            {act.failed > 0 && <span className="text-critical"><span> · </span><span>{act.failed === act.count ? 'failed, no money moved' : `${formatCount(act.failed)} did not go through`}</span></span>}
          </dd>
        </div>
      ))}
      {acts.length > limit && <div><dt>…</dt><dd>+{formatCount(acts.length - limit)}</dd></div>}
    </>
  );
}
