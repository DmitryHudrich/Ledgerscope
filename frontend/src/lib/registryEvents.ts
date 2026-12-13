const listeners = new Set<() => void>();

export function registryChanged(): void {
  for (const listener of listeners) listener();
}

export function onRegistryChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
