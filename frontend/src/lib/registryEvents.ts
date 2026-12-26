const listeners = new Set<() => void>();
let held = 0;
let missed = false;

export function registryChanged(): void {
  if (held > 0) {
    missed = true;
    return;
  }
  for (const listener of listeners) listener();
}

export function holdRegistryChanges(): () => void {
  held += 1;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    held -= 1;
    if (held === 0 && missed) {
      missed = false;
      registryChanged();
    }
  };
}

export function onRegistryChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
