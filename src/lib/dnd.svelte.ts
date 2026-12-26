// Drag & drop between panels (pointer based, so it coexists with Tauri's
// native file-drop handling) and drops of files from Finder / Explorer.

import { api } from './api';
import { childLoc, locKey, sameLoc } from './paths';
import { isMac, platform } from './platform';
import { app, type SideName } from './state/app.svelte';
import { settings } from './state/settings.svelte';
import { showError } from './state/ui.svelte';
import { trackJob } from './progress';
import { F, type Entry, type Location } from './types';

export interface DropTarget {
  side: SideName;
  /** Folder entry under the pointer (drop into it), otherwise the panel folder. */
  entryKey: string | null;
  /** A folder other than the panel's own (column view side columns), by `data-drop-loc`. */
  folder?: Location;
  /** `locKey` of `folder`, for highlighting. */
  folderKey?: string;
}

/** Whether a folder can take dropped items (the panel's own listing rules). */
export function droppable(loc: Location): boolean {
  return loc.kind === 'local' || loc.kind === 'remote' || loc.kind === 'archive';
}

/** Attribute value marking an element as a drop target for `loc`. */
export function dropAttr(loc: Location | null | undefined): string | undefined {
  return loc && droppable(loc) ? JSON.stringify(loc) : undefined;
}

export const drag = $state<{
  active: boolean;
  from: SideName | null;
  /** Folder the items come from (a side column's folder in the column view). */
  dir: Location | null;
  items: Location[];
  names: string[];
  folders: boolean[];
  x: number;
  y: number;
  over: DropTarget | null;
  move: boolean;
}>({ active: false, from: null, dir: null, items: [], names: [], folders: [], x: 0, y: 0, over: null, move: false });

/** Finds the panel/row under a viewport point using data attributes on the DOM. */
export function targetAt(x: number, y: number): DropTarget | null {
  const el = document.elementFromPoint(x, y) as HTMLElement | null;
  const panel = el?.closest<HTMLElement>('[data-side]');
  if (!panel) return null;
  const side = panel.dataset.side as SideName;
  const other = el?.closest<HTMLElement>('[data-drop-loc]');
  if (other && panel.contains(other)) {
    const folder = JSON.parse(other.dataset.dropLoc!) as Location;
    return { side, entryKey: null, folder, folderKey: locKey(folder) };
  }
  const row = el?.closest<HTMLElement>('[data-key]');
  const key = row?.dataset.key ?? null;
  const tab = app.side(side).tab;
  // The `..` row is synthetic and only exists in `visible`, not `all`.
  const entry = key ? tab.visible.find((e) => e.key === key) : undefined;
  return { side, entryKey: entry && (entry.isDir || (entry.flags & F.UP) !== 0) ? entry.key : null };
}

function destOf(t: DropTarget): Location | null {
  if (t.folder) return t.folder;
  const tab = app.side(t.side).tab;
  if (t.entryKey) {
    const e = tab.visible.find((x) => x.key === t.entryKey);
    if (e && e.flags & F.UP) return tab.listing?.parent ?? null;
    if (e) return childLoc(tab.location, e);
  }
  const loc = tab.location;
  return loc.kind === 'local' || loc.kind === 'remote' ? loc : null;
}

/** `dir`: the folder the entries are in, when not the panel's current one. */
export function startDrag(from: SideName, entries: Entry[], x: number, y: number, dir: Location = app.side(from).tab.location) {
  drag.active = true;
  drag.from = from;
  drag.dir = dir;
  drag.items = entries.map((e) => childLoc(dir, e));
  drag.names = entries.map((e) => e.name);
  drag.folders = entries.map((e) => e.isDir && !(e.flags & F.UP));
  drag.x = x;
  drag.y = y;
  drag.over = null;
}

/** Shift moves instead of copying (on macOS also ⌘, like Finder). */
export function wantsMove(e: { shiftKey: boolean; metaKey: boolean }): boolean {
  return e.shiftKey || (isMac && e.metaKey);
}

export function moveDrag(e: PointerEvent) {
  drag.x = e.clientX;
  drag.y = e.clientY;
  drag.move = wantsMove(e);
  drag.over = targetAt(e.clientX, e.clientY);
}

/** Modifier keys pressed / released while dragging (without moving the mouse). */
export function dragKey(e: KeyboardEvent) {
  if (!drag.active) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    cancelDrag();
    return;
  }
  drag.move = wantsMove(e);
}

export function cancelDrag() {
  drag.active = false;
  drag.over = null;
  drag.items = [];
}

/**
 * The pointer left the window during a drag: hand local files over to a native
 * drag so they can be dropped into Finder / Explorer / other apps.
 */
export function dragOutside(): boolean {
  // Not available on Linux yet: the drag simply stays inside the window.
  if (platform === 'linux') return false;
  const paths = drag.items.flatMap((i) => (i.kind === 'local' ? [i.path] : []));
  if (!paths.length || paths.length !== drag.items.length) return false;
  const from = drag.from;
  drag.active = false;
  drag.over = null;
  drag.items = [];
  drag.names = [];
  drag.folders = [];
  void api
    .dragOut(paths)
    .then(() => {
      if (from && settings.unmarkAfterDrop) app.side(from).tab.unmarkAll();
    })
    .catch(showError);
  return true;
}

export async function endDrag() {
  const over = drag.over;
  const items = drag.items;
  const names = drag.names;
  const folders = drag.folders;
  const el = document.elementFromPoint(drag.x, drag.y) as HTMLElement | null;
  const favoriteBar = el?.closest<HTMLElement>('[data-favorites-drop]');
  const move = drag.move;
  const from = drag.from;
  const dir = drag.dir;
  drag.active = false;
  drag.over = null;
  drag.items = [];
  drag.names = [];
  drag.folders = [];
  if (favoriteBar && items.length === 1 && folders[0]) {
    if (!settings.hotlist.some((h) => sameLoc(h.location, items[0]))) {
      settings.hotlist = [...settings.hotlist, { name: names[0], location: items[0] }];
    }
    return;
  }
  if (!over || !items.length) return;
  const dest = destOf(over);
  if (!dest) return;
  // Dropping onto the folder the items already live in does nothing.
  const own = !!from && sameLoc(dir, app.side(from).tab.location);
  if (!over.entryKey && !over.folder && from === over.side && own) return;
  if ((over.folder || !own) && sameLoc(dir, dest)) return;
  if (items.some((i) => sameLoc(i, dest))) return;
  const extracting = items[0].kind === 'archive';
  if (items[0].kind === 'archive') {
    const { ensureArchiveAccess } = await import('./archives');
    if (!(await ensureArchiveAccess(items[0].archive))) return;
  }
  try {
    const id = await api.jobEnqueue({
      op: extracting ? 'extract' : move ? 'move' : 'copy',
      sources: items,
      dest,
      options: { verify: settings.verify },
    });
    trackJob(id);
    if (from && own && settings.unmarkAfterDrop) app.side(from).tab.unmarkAll();
  } catch (e) {
    showError(e);
  }
}

/** Files dropped from the OS (Finder / Explorer). Position is in physical pixels. */
export function dropPaths(paths: string[], pos: { x: number; y: number }) {
  if (!paths.length) return;
  const scale = window.devicePixelRatio || 1;
  const target = targetAt(pos.x / scale, pos.y / scale) ?? { side: app.activeSide, entryKey: null };
  const dest = destOf(target);
  if (!dest) return;
  void api
    .jobEnqueue({
      op: 'copy',
      sources: paths.map((p) => ({ kind: 'local', path: p })),
      dest,
      options: { verify: settings.verify },
    })
    .then(trackJob, showError);
}
