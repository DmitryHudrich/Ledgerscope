import { useState, type ReactNode } from 'react';

import { labelSourceApi, rpcPoolApi } from '../../api/account';
import { stopTask } from '../../api/tasks';
import type { ChainInfo } from '../../api/types';
import { cancelAddingNodes } from '../../lib/rpcDiscovery';
import type { BackgroundTask, Tasks } from '../../lib/useTasks';
import type { MonitorState } from '../../lib/useMonitor';
import { errorText } from '../Modal';
import { BuildProgress } from '../monitor/BuildProgress';
import { ScanProgress } from '../monitor/ScanProgress';
import { Button, cx } from '../ui';

interface Props {
  tasks: Tasks;
  chains: ChainInfo[];
  monitor: MonitorState;
  sweep: boolean;
  onCancel: () => void;
  onSkipLabels: (chainId: number) => void;
  onOpenMonitor: () => void;
  onOpenRpc: (() => void) | undefined;
}

export function TasksPanel({ tasks, chains, monitor, sweep, onCancel, onSkipLabels, onOpenMonitor, onOpenRpc }: Props) {
  const { running, finished, unreachable, clearFinished, refresh } = tasks;
  const [failure, setFailure] = useState<string | null>(null);
  const attempt = (work: Promise<unknown>) => {
    setFailure(null);
    work.catch((cause) => setFailure(errorText(cause))).finally(refresh);
  };
  const cancel = (task: BackgroundTask) => {
    const chainId = task.chainId;
    if (task.own) return onCancel;
    const [group, job] = task.key.split(':');
    if (group === 'scan' || group === 'build') return () => attempt(stopTask(group, Number(job)));
    if (chainId === null) return undefined;
    if (group === 'adding') return () => cancelAddingNodes(chainId);
    if (task.kind === 'backfill' || task.kind === 'nodes' || task.kind === 'survey') {
      const kind = task.kind;
      return () => attempt(stopTask(kind, chainId));
    }
    if (task.kind === 'labels') {
      return () => {
        onSkipLabels(chainId);
        attempt(labelSourceApi.control(chainId, 'cancel'));
      };
    }
    return () => attempt(rpcPoolApi.cancelDiscovery(chainId));
  };
  const progress = (task: BackgroundTask) => {
    if (!task.running) return null;
    const scan = monitor.scans.find((job) => task.key === `scan:${job.id}`);
    if (scan) return <ScanProgress job={scan} calls={monitor.calls} onOpenMonitor={onOpenMonitor} />;
    const build = monitor.builds.find((job) => task.key === `build:${job.id}`);
    return build ? <BuildProgress job={build} sweep={sweep} /> : null;
  };
  const row = (task: BackgroundTask) => (
    <TaskRow
      key={task.key}
      task={task}
      chain={chains.find((chain) => chain.chain_id === task.chainId)?.name ?? (task.chainId === null ? null : `Chain ${task.chainId}`)}
      onOpen={task.kind === 'scan' ? onOpenMonitor : task.kind === 'discovery' ? onOpenRpc : undefined}
      onCancel={task.cancellable ? cancel(task) : undefined}
      onPause={task.running && task.kind === 'labels' && task.chainId !== null
        ? () => attempt(labelSourceApi.control(task.chainId!, task.paused ? 'resume' : 'pause'))
        : undefined}
      progress={progress(task)}
    />
  );

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto p-2 text-xs text-text-secondary">
      {failure && <p className="m-0 text-critical" role="alert">{failure}</p>}
      {unreachable && <p className="m-0 text-critical" role="alert">{unreachable}</p>}
      <section className="grid gap-1.5">
        <h3 className="m-0 text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">{`Running · ${running.length}`}</h3>
        {running.length === 0 ? <p className="m-0 text-text-muted">Nothing is running</p> : running.map(row)}
      </section>
      {finished.length > 0 && (
        <section className="grid gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">Finished</h3>
            <Button variant="ghost" onClick={clearFinished}>Clear finished</Button>
          </div>
          {finished.map(row)}
        </section>
      )}
    </div>
  );
}

function TaskRow({ task, chain, onOpen, onCancel, onPause, progress }: {
  task: BackgroundTask;
  chain: string | null;
  onOpen: (() => void) | undefined;
  onCancel: (() => void) | undefined;
  onPause: (() => void) | undefined;
  progress: ReactNode;
}) {
  const percent = task.percent === null ? null : Math.round(task.percent);
  return (
    <article className="grid gap-1 rounded-ui-sm border border-hairline bg-plane px-2.5 py-2">
      <div className="flex items-baseline justify-between gap-2">
        <span className="min-w-0 truncate font-semibold text-text-primary">{task.title}</span>
        <span className="flex flex-none items-center gap-2">
          {chain && <span className="text-[11px] text-text-muted">{chain}</span>}
          {progress === null && percent !== null && <span className="font-semibold tabular-nums text-text-primary">{percent}%</span>}
          {onOpen && <Button variant="ghost" onClick={onOpen}>Show</Button>}
          {onPause && <Button onClick={onPause}>{task.paused ? 'Resume' : 'Pause'}</Button>}
          {onCancel && <Button onClick={onCancel}>{task.kind === 'scan' ? 'Stop fetching' : 'Cancel'}</Button>}
        </span>
      </div>
      {progress ?? (
        <>
          {task.running && (
            <div
              className="h-1.5 overflow-hidden rounded-full bg-hairline"
              role="progressbar"
              aria-label={task.title}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent ?? undefined}
            >
              <div
                className={cx('h-full rounded-full bg-accent', percent === null ? 'w-1/3 animate-pulse' : '[transition:width_300ms_ease]')}
                style={percent === null ? undefined : { width: `${percent}%` }}
              />
            </div>
          )}
          {task.details.length > 0 && (
            <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-[11px] tabular-nums">
              {task.details.map((detail, index) => <span key={index}>{detail}</span>)}
            </div>
          )}
        </>
      )}
      {task.error && <div className="break-words text-[11px] text-critical">{task.error}</div>}
    </article>
  );
}
