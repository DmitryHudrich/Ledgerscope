import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from 'react';

const PREFIX = 'ledgerscope:ui:';

export type Parse<T> = (raw: unknown) => T | undefined;

export const flag: Parse<boolean> = (raw) => (typeof raw === 'boolean' ? raw : undefined);

export const text: Parse<string> = (raw) => (typeof raw === 'string' && raw.length <= 2000 ? raw : undefined);

export const maybeText: Parse<string | null> = (raw) => (raw === null ? null : text(raw));

export function oneOf<T extends string | number>(values: readonly T[]): Parse<T> {
  return (raw) => values.find((value) => value === raw);
}

export function listOf<T>(item: Parse<T>): Parse<T[]> {
  return (raw) => (Array.isArray(raw) ? raw.flatMap((value) => {
    const parsed = item(value);
    return parsed === undefined ? [] : [parsed];
  }).slice(-5000) : undefined);
}

export function readStored<T>(key: string, fallback: T, parse: Parse<T>): T {
  try {
    const stored = localStorage.getItem(PREFIX + key);
    if (stored === null) return fallback;
    const parsed = parse(JSON.parse(stored));
    return parsed === undefined ? fallback : parsed;
  } catch {
    return fallback;
  }
}

export function writeStored(key: string, value: unknown): void {
  try {
    localStorage.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    return;
  }
}

export function useStored<T>(key: string, fallback: T, parse: Parse<T>): [T, Dispatch<SetStateAction<T>>] {
  const [held, setHeld] = useState(() => ({ key, value: readStored(key, fallback, parse) }));
  const current = held.key === key ? held : { key, value: readStored(key, fallback, parse) };
  if (current !== held) setHeld(current);
  useEffect(() => {
    writeStored(current.key, current.value);
  }, [current.key, current.value]);
  const setValue = useCallback<Dispatch<SetStateAction<T>>>((next) => {
    setHeld((before) => ({
      key: before.key,
      value: typeof next === 'function' ? (next as (value: T) => T)(before.value) : next,
    }));
  }, []);
  return [current.value, setValue];
}

export function useStoredSet<T extends string = string>(key: string, item: Parse<T> = text as Parse<T>): [Set<T>, Dispatch<SetStateAction<Set<T>>>] {
  const [value, setValue] = useState<Set<T>>(() => new Set(readStored<T[]>(key, [], listOf(item))));
  useEffect(() => {
    writeStored(key, [...value]);
  }, [key, value]);
  return [value, setValue];
}
