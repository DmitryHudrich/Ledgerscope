import type { LabelFetch } from '../lib/useLabelFetch';
import { Button, Panel } from './ui';

export function LabelFetchIndicator({ fetch }: { fetch: LabelFetch }) {
  if (!fetch.visible) return null;
  const { progress, error } = fetch;
  const percent = progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0;
  const asked = progress.done - progress.failed;

  return (
    <Panel
      className="absolute bottom-[calc(var(--sheet-h)+12px)] right-[calc(var(--inspector-w)+12px)] z-30 grid w-[260px] gap-1.5 px-3 py-2.5 text-xs text-text-secondary shadow-pop"
      role="status"
      aria-label="Labels being fetched"
    >
      <div className="flex items-center justify-between gap-2">
        <span className="font-semibold text-text-primary">
          {progress.running ? 'Fetching labels' : 'Labels fetched'}
        </span>
        {!progress.running && (
          <Button variant="ghost" className="h-6 px-2 text-xs" onClick={fetch.dismiss}>Dismiss</Button>
        )}
      </div>
      {progress.total > 0 && (
        <>
          <div className="flex items-center justify-between tabular-nums">
            <span>{asked} of {progress.total} asked</span>
            <span>{percent}%</span>
          </div>
          <div className="h-1.5 overflow-hidden rounded-full bg-[color-mix(in_srgb,var(--text-primary)_10%,transparent)]">
            <div className="h-full bg-accent [transition:width_200ms_ease]" style={{ width: `${percent}%` }} />
          </div>
        </>
      )}
      {progress.failed > 0 && <div className="text-critical">{progress.failed} could not be asked</div>}
      {progress.note && <div className="text-text-muted">{progress.note}</div>}
      {error && <div className="text-critical">{error}</div>}
    </Panel>
  );
}
