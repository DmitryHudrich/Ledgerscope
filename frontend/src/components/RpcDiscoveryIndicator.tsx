import type { ChainInfo } from '../api/types';
import { dismissDiscovery, isBusy, useDiscoveryJobs, type DiscoveryJob } from '../lib/rpcDiscovery';
import { Button, Panel } from './ui';

function line(job: DiscoveryJob) {
  if (job.adding) return `Checking ${job.picked.size} node${job.picked.size === 1 ? '' : 's'}…`;
  if (job.probing) return job.total > 0 ? `Probed ${job.probed} of ${job.total} · ${job.found?.length ?? 0} answered` : 'Probing public nodes…';
  if (job.error) return job.error;
  if (job.notice) return job.notice;
  const fresh = job.found?.filter((node) => !node.added).length ?? 0;
  return job.found && job.found.length > 0 ? `${job.found.length} answered, ${fresh} not in the pool yet.` : 'No public node answered.';
}

export function RpcDiscoveryIndicator({ chains, onOpen }: { chains: ChainInfo[]; onOpen: () => void }) {
  const jobs = [...useDiscoveryJobs().values()].filter((job) => job.watched === 0 && (isBusy(job) || !job.seen));
  if (jobs.length === 0) return null;

  return (
    <Panel
      className="absolute bottom-[calc(var(--sheet-h)+12px)] left-3 z-30 grid w-[280px] gap-1.5 px-3 py-2.5 text-xs text-text-secondary shadow-pop"
      role="status"
      aria-label="RPC nodes being probed"
    >
      {jobs.map((job) => {
        const name = chains.find((chain) => chain.chain_id === job.chainId)?.name ?? `Chain ${job.chainId}`;
        const running = isBusy(job);
        const percent = job.probing && job.total > 0 ? Math.round((job.probed / job.total) * 100) : null;
        return (
          <div key={job.chainId} className="grid gap-1">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-text-primary">RPC nodes · {name}</span>
              <span className="flex gap-1">
                <Button variant="ghost" className="h-6 px-2 text-xs" onClick={onOpen}>Show</Button>
                {!running && <Button variant="ghost" className="h-6 px-2 text-xs" onClick={() => dismissDiscovery(job.chainId)}>Dismiss</Button>}
              </span>
            </div>
            <div className={job.error && !running ? 'text-critical' : undefined}>{line(job)}</div>
            {running && (
              <div className="h-1 overflow-hidden rounded-full bg-[color-mix(in_srgb,var(--text-primary)_10%,transparent)]">
                {percent === null
                  ? <div className="h-full w-1/3 animate-pulse bg-accent" />
                  : <div className="h-full bg-accent [transition:width_200ms_ease]" style={{ width: `${percent}%` }} />}
              </div>
            )}
          </div>
        );
      })}
    </Panel>
  );
}
