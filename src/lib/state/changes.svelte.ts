// Folder changes for views that keep listings of their own (the column view's
// side columns), next to the panels' own reloads in App.svelte.

type Listener = (keys: Set<string>) => void;
const listeners = new Set<Listener>();

/** Calls `fn` with the location keys of folders that changed; returns the unsubscribe. */
export function onDirChange(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function notifyDirChange(keys: Iterable<string>) {
  const set = new Set(keys);
  if (set.size) for (const fn of listeners) fn(set);
}

/** Extra local folders to watch for outside changes, by owner (e.g. a tab id). */
export const extraWatch = $state<Record<string, string[]>>({});
