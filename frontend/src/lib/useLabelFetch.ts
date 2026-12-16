import { useCallback, useEffect, useRef, useState } from 'react';

import { labelSourceApi, type RefetchProgress, type SourcedLabel } from '../api/account';
import { errorText } from '../components/Modal';

const CHUNK = 5000;
const AUTO_BATCH = 500;
const POLL_MS = 1500;
const DEBOUNCE_MS = 600;
const LIVE_MS = 4000;

const IDLE: RefetchProgress = { running: false, provider: null, total: 0, done: 0, failed: 0, note: null };

interface Options {
  chainId: number | null;
  signedIn: boolean;
  auto: boolean;
  canvasAddresses: string[];
  onStored: (labels: SourcedLabel[]) => void;
}

export interface LabelFetch {
  progress: RefetchProgress;
  error: string | null;
  fetchLabels: (addresses: string[], options?: { force?: boolean; provider?: string }) => Promise<void>;
  dismiss: () => void;
  visible: boolean;
}

export function useLabelFetch({ chainId, signedIn, auto, canvasAddresses, onStored }: Options): LabelFetch {
  const [progress, setProgress] = useState<RefetchProgress>(IDLE);
  const [error, setError] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(true);
  const asked = useRef<{ chainId: number | null; seen: Set<string> }>({ chainId: null, seen: new Set() });
  const unsupported = useRef<number | null>(null);
  const wasRunning = useRef(false);
  const onStoredRef = useRef(onStored);
  onStoredRef.current = onStored;
  const addressesRef = useRef(canvasAddresses);
  addressesRef.current = canvasAddresses;

  const fetchLabels = useCallback(async (addresses: string[], options: { force?: boolean; provider?: string } = {}) => {
    if (chainId === null || addresses.length === 0) return;
    try {
      let latest: RefetchProgress | null = null;
      for (let start = 0; start < addresses.length; start += CHUNK) {
        latest = await labelSourceApi.fetch(chainId, addresses.slice(start, start + CHUNK), options);
      }
      if (latest) {
        setProgress(latest);
        setDismissed(false);
      }
      setError(null);
    } catch (cause) {
      setError(errorText(cause));
      setDismissed(false);
    }
  }, [chainId]);

  useEffect(() => {
    if (chainId === null || !signedIn) return;
    labelSourceApi.progress(chainId).then(setProgress).catch(() => undefined);
  }, [chainId, signedIn]);

  const running = progress.running;

  useEffect(() => {
    if (!running || chainId === null) return;
    const timer = window.setInterval(() => {
      labelSourceApi.progress(chainId).then(setProgress).catch(() => undefined);
    }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [running, chainId]);

  const pullStored = useCallback((chain: number) => {
    const addresses = addressesRef.current;
    for (let start = 0; start < addresses.length; start += CHUNK) {
      labelSourceApi.stored(chain, addresses.slice(start, start + CHUNK))
        .then((stored) => onStoredRef.current(stored.labels))
        .catch(() => undefined);
    }
  }, []);

  useEffect(() => {
    if (chainId === null || !signedIn || canvasAddresses.length === 0) return;
    const timer = window.setTimeout(() => pullStored(chainId), DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [chainId, signedIn, canvasAddresses, pullStored]);

  const done = progress.done;
  const pulledAt = useRef({ done: 0, at: 0 });

  useEffect(() => {
    if (!running || chainId === null) return;
    const now = Date.now();
    if (done <= pulledAt.current.done || now - pulledAt.current.at < LIVE_MS) return;
    pulledAt.current = { done, at: now };
    pullStored(chainId);
  }, [running, done, chainId, pullStored]);

  useEffect(() => {
    if (wasRunning.current && !running && chainId !== null) pullStored(chainId);
    if (!wasRunning.current && running) pulledAt.current = { done: 0, at: Date.now() };
    wasRunning.current = running;
  }, [running, chainId, pullStored]);

  useEffect(() => {
    if (asked.current.chainId !== chainId) asked.current = { chainId, seen: new Set() };
  }, [chainId]);

  useEffect(() => {
    if (!auto || !signedIn || chainId === null || canvasAddresses.length === 0) return;
    if (unsupported.current === chainId) return;
    if (asked.current.chainId !== chainId) asked.current = { chainId, seen: new Set() };
    const fresh = canvasAddresses.filter((address) => !asked.current.seen.has(address)).slice(0, AUTO_BATCH);
    if (fresh.length === 0) return;
    const timer = window.setTimeout(() => {
      for (const address of fresh) asked.current.seen.add(address);
      labelSourceApi.fetch(chainId, fresh, { force: false })
        .then((next) => {
          setProgress(next);
          if (next.running) setDismissed(false);
        })
        .catch(() => {
          unsupported.current = chainId;
        });
    }, DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [auto, signedIn, chainId, canvasAddresses, running]);

  const dismiss = useCallback(() => {
    setDismissed(true);
    setError(null);
  }, []);

  const finishedWithTrouble = !running && (progress.failed > 0 || !!progress.note || error !== null);
  const visible = !dismissed && (running || finishedWithTrouble);

  return { progress, error, fetchLabels, dismiss, visible };
}
