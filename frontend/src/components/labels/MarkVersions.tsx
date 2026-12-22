import { useCallback, useEffect, useState } from 'react';

import { labelMarksApi, type LabelMarkVersion } from '../../api/labelMarks';
import { formatRelative } from '../../lib/format';
import { labelMark, reloadLabelMarks, setLabelMark, useLabelDisplay } from '../../lib/labelDisplay';
import { errorText } from '../Modal';
import { Button } from '../ui';

export function MarkVersions({ chain, address, value, source, fetchedAt, fallbackEvidence }: {
  chain: number;
  address: string;
  value: string;
  source: string;
  fetchedAt: number | null;
  fallbackEvidence: string;
}) {
  useLabelDisplay();
  const mark = labelMark(chain, address, value);
  const [versions, setVersions] = useState<LabelMarkVersion[] | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    try {
      setVersions(await labelMarksApi.versions(chain, address, value));
    } catch (cause) {
      setError(errorText(cause));
      setVersions([]);
    }
  }, [address, chain, value]);

  useEffect(() => {
    void reload();
  }, [reload, mark?.confidence, mark?.evidence]);

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      setConfirming(null);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  if (versions === null) return <p className="m-0 text-[11px] text-text-muted">Loading versions…</p>;

  return (
    <div className="grid gap-1 border-l border-hairline pl-3">
      {versions.map((version, index) => (
        <div key={version.id} className="grid gap-0.5 rounded-ui-sm px-2 py-1 hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
          <div className="flex items-center gap-2 text-[11px]">
            <span className="text-[10px] tabular-nums text-text-muted">v{versions.length - index + 1}</span>
            <span className="tabular-nums">{`${version.confidence ?? 100}%`}</span>
            <span className="min-w-0 flex-1 text-[10px] text-text-muted">
              {`${version.changed_by_name} · ${formatRelative(Date.parse(version.created_at) / 1000)}`}
            </span>
            {version.current && <span className="text-[10px] uppercase tracking-[0.06em] text-accent">current</span>}
            {confirming === version.id ? (
              <>
                <span className="text-critical">The version is erased for good. This cannot be undone.</span>
                <Button variant="ghost" className="text-critical" disabled={busy} onClick={() => void attempt(async () => {
                  await labelMarksApi.eraseVersion(version.id);
                  await reloadLabelMarks();
                })}>Erase for good</Button>
                <Button variant="ghost" onClick={() => setConfirming(null)}>Keep</Button>
              </>
            ) : (
              <>
                {!version.current && (
                  <Button variant="ghost" disabled={busy} onClick={() => void attempt(() => setLabelMark({
                    chain_id: chain,
                    address,
                    value,
                    main: mark?.main ?? false,
                    hidden: mark?.hidden ?? false,
                    confidence: version.confidence,
                    evidence: version.evidence,
                  }))}>Restore</Button>
                )}
                <Button variant="ghost" className="text-critical" disabled={busy} onClick={() => setConfirming(version.id)}>Erase</Button>
              </>
            )}
          </div>
          <span className="break-words text-[11px] text-text-secondary" data-no-i18n>{version.evidence ?? fallbackEvidence}</span>
        </div>
      ))}
      <div className="grid gap-0.5 rounded-ui-sm px-2 py-1 hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
        <div className="flex items-center gap-2 text-[11px]">
          <span className="text-[10px] tabular-nums text-text-muted">v1</span>
          <span className="tabular-nums">100%</span>
          <span className="min-w-0 flex-1 text-[10px] text-text-muted" data-no-i18n>
            {fetchedAt === null ? source : `${source} · ${formatRelative(fetchedAt)}`}
          </span>
          {(mark?.confidence ?? null) === null && !mark?.evidence ? (
            <span className="text-[10px] uppercase tracking-[0.06em] text-accent">current</span>
          ) : (
            <Button variant="ghost" disabled={busy} onClick={() => void attempt(() => setLabelMark({
              chain_id: chain,
              address,
              value,
              main: mark?.main ?? false,
              hidden: mark?.hidden ?? false,
              confidence: null,
              evidence: null,
            }))}>Restore</Button>
          )}
        </div>
        <span className="break-words text-[11px] text-text-secondary" data-no-i18n>{fallbackEvidence}</span>
      </div>
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
    </div>
  );
}
