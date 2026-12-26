<script lang="ts" module>
  import type { Entry as CEntry } from '../lib/types';

  /** Listings of folders shown as side columns, by location key. */
  const cache = new Map<string, { entries: CEntry[]; at: number }>();
  const CACHE_MAX = 30;
  /** Side columns older than this are read again when shown. */
  const STALE_MS = 10_000;

  function remember(key: string, entries: CEntry[]) {
    cache.delete(key);
    cache.set(key, { entries, at: Date.now() });
    if (cache.size > CACHE_MAX) cache.delete(cache.keys().next().value!);
  }
</script>

<script lang="ts">
  // macOS Finder style column view. The tab's current folder is the active
  // column (all panel commands work on it as in the other views); the folders
  // above it are columns to the left, and the folder or file under the cursor
  // is previewed in a column to the right.
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Cloud from '@lucide/svelte/icons/cloud';
  import { commitRename, renameStep } from '../lib/actions';
  import { untrack } from 'svelte';
  import { api, type BackendLocation } from '../lib/api';
  import { backgroundMenu, entryMenu } from '../lib/contextMenu';
  import { drag, dropAttr } from '../lib/dnd.svelte';
  import { formatDate, formatSize } from '../lib/format';
  import { localeTag, t } from '../lib/i18n/index.svelte';
  import { setMetrics } from '../lib/panelKeys.svelte';
  import { childLoc, locKey, sameLoc } from '../lib/paths';
  import { isWindows } from '../lib/platform';
  import { backgroundPointerDown, canOpenContextMenu, itemPointerDown } from '../lib/pointer';
  import { sortEntries } from '../lib/sort';
  import type { SideName } from '../lib/state/app.svelte';
  import { extraWatch, onDirChange } from '../lib/state/changes.svelte';
  import { settings } from '../lib/state/settings.svelte';
  import { toEntry, type Tab } from '../lib/state/tab.svelte';
  import { NAME_LINE_H, nameLines, rowHeight } from '../lib/theme';
  import { F, type Entry, type Location, type Volume } from '../lib/types';
  import ColumnList from './ColumnList.svelte';
  import FileIcon from './FileIcon.svelte';
  import RenameInput from './RenameInput.svelte';

  let { tab, side, active }: { tab: Tab; side: SideName; active: boolean } = $props();

  const COL_W = 240;

  let strip: HTMLDivElement;
  let viewport: HTMLDivElement;
  let stripWidth = $state(800);
  let scrollTop = $state(0);
  let height = $state(300);

  const locale = $derived(localeTag());
  const lines = $derived(nameLines());
  const rowH = $derived(rowHeight(settings.density, isWindows) + (lines - 1) * NAME_LINE_H);
  const items = $derived(tab.visible);
  const start = $derived(Math.max(0, Math.floor(scrollTop / rowH) - 10));
  const end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowH) + 10));
  const slice = $derived(items.slice(start, end));

  const isBackend = (l: Location): l is BackendLocation => l.kind !== 'search' && l.kind !== 'query';

  /** Hidden files and sort order as in the current folder. */
  function arrange(list: Entry[], loc: Location): Entry[] {
    if (!settings.showHidden) list = list.filter((e) => (e.flags & F.HIDDEN) === 0);
    if (loc.kind === 'drives') return list;
    const key = tab.sortKey.startsWith('m:') ? 'name' : tab.sortKey;
    return sortEntries(list, key, tab.sortDesc, locale);
  }

  /** Whether `e` (in folder `dir`) is the way to `next`. */
  function leadsTo(dir: Location, e: Entry, next: Location): boolean {
    const c = childLoc(dir, e);
    if (sameLoc(c, next)) return true;
    // An archive's root shows up as its file in the folder above.
    return next.kind === 'archive' && !next.inner && c.kind === 'local' && sameLoc(c, { kind: 'local', path: next.archive });
  }

  // ------------------------------------------------------------ side columns

  /** Listings loaded for side columns (by location key); bumps re-render. */
  let lists = $state.raw<Record<string, Entry[]>>({});

  function store(loc: Location, entries: Entry[]) {
    const key = locKey(loc);
    remember(key, entries);
    lists = { ...lists, [key]: entries };
  }

  /** Reads in flight, by location key (the latest one wins). */
  const pending = new Map<string, number>();
  let readSeq = 0;

  async function load(loc: BackendLocation, force = false) {
    const key = locKey(loc);
    if (pending.has(key) && !force) return;
    const seq = ++readSeq;
    pending.set(key, seq);
    try {
      const listing = await api.listDir(loc);
      if (pending.get(key) === seq) store(loc, listing.entries.map(toEntry));
    } catch {
      if (pending.get(key) === seq) store(loc, []);
    } finally {
      if (pending.get(key) === seq) pending.delete(key);
    }
  }

  /** Shows the cached listing of `loc`; reads it again when missing or old. */
  function ensure(loc: Location, delay = 0): (() => void) | undefined {
    if (!isBackend(loc)) return;
    const key = locKey(loc);
    const hit = cache.get(key);
    if (hit && lists[key] !== hit.entries) lists = { ...lists, [key]: hit.entries };
    if (hit && Date.now() - hit.at <= STALE_MS) return;
    const timer = setTimeout(() => void load(loc), hit ? 0 : delay);
    return () => clearTimeout(timer);
  }

  /** Columns to the left: the folders above the current one. */
  const ancestors = $derived.by(() => {
    const crumbs = tab.listing?.crumbs ?? [];
    let here = crumbs.length - 1;
    while (here >= 0 && !sameLoc(crumbs[here].location, tab.location)) here--;
    if (here <= 0) return [];
    return crumbs.slice(0, here).map((c, i) => ({ location: c.location, next: crumbs[i + 1].location }));
  });

  // The current folder becomes a side column when going deeper: keep it.
  $effect(() => {
    const loc = tab.location;
    const all = tab.all;
    if (tab.listing && isBackend(loc)) remember(locKey(loc), all);
  });

  $effect(() => {
    const locs = ancestors.map((a) => a.location);
    untrack(() => locs.forEach((l) => ensure(l)));
  });

  const columns = $derived(
    ancestors.map((a) => {
      const entries = arrange(lists[locKey(a.location)] ?? [], a.location);
      return { ...a, entries, selected: entries.find((e) => leadsTo(a.location, e, a.next))?.key ?? null };
    }),
  );

  function pickAncestor(dir: Location, next: Location, e: Entry) {
    if (leadsTo(dir, e, next)) return void tab.navigate(next);
    if (e.isDir) return void tab.navigate(childLoc(dir, e));
    void tab.navigate(dir, { focus: e.key });
  }

  // ------------------------------------------------------------ preview column

  const current = $derived(tab.current && !(tab.current.flags & F.UP) ? tab.current : undefined);
  /** Folder shown to the right (the one under the cursor). */
  const previewLoc = $derived.by<Location | null>(() => {
    const c = current;
    if (!c || !c.isDir) return null;
    const loc = childLoc(tab.location, c);
    return isBackend(loc) && !sameLoc(loc, tab.location) ? loc : null;
  });
  const previewEntries = $derived.by(() => {
    const loc = previewLoc;
    const list = loc ? lists[locKey(loc)] : undefined;
    return loc && list ? arrange(list, loc) : undefined;
  });

  // Read after a short pause so moving the cursor quickly stays light.
  $effect(() => {
    const loc = previewLoc;
    if (loc) return untrack(() => ensure(loc, 150));
  });

  function pickPreview(e: Entry) {
    const loc = previewLoc;
    if (!loc) return;
    if (e.isDir) void tab.navigate(childLoc(loc, e));
    else void tab.navigate(loc, { focus: e.key });
  }

  // ------------------------------------------------------------ changes

  /** Folders on screen besides the current one. */
  const shown = $derived([...ancestors.map((a) => a.location), ...(previewLoc ? [previewLoc] : [])]);

  // Copies into a side column, or changes made by other apps: read it again.
  $effect(() =>
    onDirChange((keys) => {
      for (const k of keys) cache.delete(k);
      for (const loc of shown) if (isBackend(loc) && keys.has(locKey(loc))) void load(loc, true);
    }),
  );

  // Watch the side columns' folders like the panels' own.
  $effect(() => {
    const owner = `columns:${side}`;
    extraWatch[owner] = shown.flatMap((l) => (l.kind === 'local' ? [l.path] : []));
    return () => delete extraWatch[owner];
  });

  // ------------------------------------------------------------ drive names

  let volumes = $state.raw<Volume[]>([]);
  const needVolumes = $derived(tab.location.kind === 'drives' || ancestors.some((a) => a.location.kind === 'drives'));
  $effect(() => {
    if (needVolumes) void api.volumes().then((v) => (volumes = v)).catch(() => {});
  });
  function driveLabel(e: Entry): string {
    return volumes.find((v) => v.path === e.name)?.name ?? e.name;
  }

  // ------------------------------------------------------------ active column

  $effect(() => {
    const per = Math.max(1, Math.floor(height / rowH));
    setMetrics(tab, { perPage: per, cols: 1, rowsPerCol: per });
  });

  $effect(() => {
    void tab.revealTick;
    const i = tab.cursor;
    if (!viewport) return;
    const top = i * rowH;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (top + rowH > viewport.scrollTop + height) viewport.scrollTop = top + rowH - height;
  });

  // A new folder: the active column, with room for the preview next to it,
  // scrolled into view (on narrow panels the active column comes first).
  $effect(() => {
    void locKey(tab.location);
    const n = ancestors.length;
    const w = stripWidth;
    if (!strip) return;
    requestAnimationFrame(() => {
      const left = n * COL_W;
      const max = strip.scrollWidth - strip.clientWidth;
      strip.scrollLeft = Math.max(0, Math.min(max, left, left + 2 * COL_W - w));
    });
  });

  /** A side column's own folder is the drop target (not one of its rows). */
  function dropOn(loc: Location | null): boolean {
    return !!loc && drag.active && drag.over?.side === side && drag.over.folderKey === locKey(loc);
  }

  function onContext(e: MouseEvent, entry: Entry | null) {
    e.preventDefault();
    if (canOpenContextMenu(e, entry)) {
      if (entry && !(entry.flags & F.UP)) void entryMenu(tab);
      else void backgroundMenu(tab);
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="strip" bind:this={strip} bind:clientWidth={stripWidth} oncontextmenu={(e) => onContext(e, null)} style="--col-w: {COL_W}px">
  {#each columns as c (locKey(c.location))}
    <div class="column" class:drop={dropOn(c.location)} data-drop-loc={dropAttr(c.location)}>
      <ColumnList
        {side}
        entries={c.entries}
        location={c.location}
        selected={c.selected}
        label={c.location.kind === 'drives' ? driveLabel : undefined}
        onPick={(e) => pickAncestor(c.location, c.next, e)}
      />
    </div>
  {/each}

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="column current viewport"
    bind:this={viewport}
    bind:clientHeight={height}
    onscroll={() => (scrollTop = viewport.scrollTop)}
    onpointerdown={(e) => backgroundPointerDown(e, side, tab)}
    style="--row-h: {rowH}px; --lines: {lines}"
  >
    <div class="spacer" style="height: {items.length * rowH}px">
      {#each slice as e, i (e.key)}
        {@const index = start + i}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="row"
          class:cursor={index === tab.cursor}
          class:active
          class:marked={tab.marked.has(e.key)}
          class:hidden-file={(e.flags & F.HIDDEN) !== 0}
          class:diff={tab.diff.has(e.key)}
          class:drop={drag.active && drag.over?.side === side && drag.over.entryKey === e.key}
          data-key={e.key}
          style="top: {index * rowH}px"
          title={e.name.length > 30 ? e.name : undefined}
          onpointerdown={(ev) => itemPointerDown(ev, side, tab, e, index)}
          oncontextmenu={(ev) => {
            ev.stopPropagation();
            onContext(ev, e);
          }}
        >
          <FileIcon entry={e} location={tab.location} size={16} />
          {#if tab.renaming === e.key}
            <RenameInput value={e.name} isDir={e.isDir} onDone={(v) => (v === null ? (tab.renaming = null) : commitRename(tab, e, v))} onStep={(v, d) => renameStep(tab, e, v, d)} />
          {:else}
            <span class="label" class:wrap={lines > 1}>{tab.location.kind === 'drives' ? driveLabel(e) : e.name}</span>
            {#if e.flags & F.CLOUD}<span class="cloudmark" title={t('cloud.onlineOnly')}><Cloud size={12} /></span>{/if}
            {#if e.groupSize}
              <button
                class="group"
                class:open={tab.expandedGroups.has(e.key)}
                tabindex="-1"
                title={t('groups.tip', { names: (tab.groupMembers(e.key) ?? []).map((m) => m.ext).join(', ') })}
                onpointerdown={(ev) => ev.stopPropagation()}
                onclick={() => tab.toggleGroup(e.key)}>+{e.groupSize - 1}</button
              >
            {/if}
            {#if e.isDir && !(e.flags & F.UP)}<ChevronRight size={13} class="chev" />{/if}
          {/if}
        </div>
      {/each}
    </div>
    {#if tab.listing && items.length === 0 && !tab.loading}
      <div class="empty">{tab.filter ? t('panel.noMatch') : t('panel.empty')}</div>
    {/if}
  </div>

  <div class="column preview" class:drop={dropOn(previewLoc)} data-drop-loc={dropAttr(previewLoc)}>
    {#if previewLoc && previewEntries}
      {#if previewEntries.length === 0}
        <div class="empty">{t('panel.empty')}</div>
      {:else}
        <ColumnList {side} entries={previewEntries} location={previewLoc} preview onPick={pickPreview} />
      {/if}
    {:else if current && !current.isDir}
      <div class="info">
        <FileIcon entry={current} location={tab.location} size={128} thumb />
        <div class="name">{current.name}</div>
        <div class="muted">{formatSize(current.size, locale, settings.sizeFormat)}</div>
        {#if current.mtime}<div class="muted">{formatDate(current.mtime, locale)}</div>{/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .strip {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow-x: auto;
    overflow-y: hidden;
  }
  .column {
    flex: none;
    width: var(--col-w);
    height: 100%;
    border-right: 1px solid var(--border);
    position: relative;
    min-height: 0;
  }
  .column.current {
    overflow-y: auto;
    overflow-x: hidden;
    outline: none;
  }
  .column.drop {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  /* The last column takes the room that is left. */
  .column.preview {
    flex: 1 0 var(--col-w);
    border-right: none;
  }
  .spacer {
    position: relative;
    min-height: 100%;
  }
  .row {
    position: absolute;
    left: 4px;
    right: 4px;
    height: var(--row-h);
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 4px 0 6px;
    border-radius: var(--r-s);
    color: var(--text-list);
    contain: strict;
  }
  .row.marked {
    color: var(--list-mark-fg);
  }
  .row.cursor {
    background: var(--cursor-bg-inactive);
    color: var(--cursor-fg-inactive);
  }
  .row.cursor.active {
    background: var(--cursor-bg);
    color: var(--cursor-fg);
  }
  .row.cursor.marked {
    color: var(--list-mark-fg);
  }
  :global(:root[data-platform='windows']) .row.cursor.active::before {
    content: '';
    position: absolute;
    left: 0;
    top: 25%;
    bottom: 25%;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
  }
  .row:not(.cursor):hover {
    background: var(--bg-hover);
  }
  .row.hidden-file .label,
  .row.hidden-file :global(img) {
    opacity: 0.55;
  }
  .row.diff .label {
    color: var(--diff-fg);
  }
  .row.drop {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label.wrap {
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: var(--lines);
    line-clamp: var(--lines);
    -webkit-box-orient: vertical;
    word-break: break-word;
    line-height: 15px;
  }
  .row :global(.chev) {
    flex: none;
    opacity: 0.55;
  }
  .cloudmark {
    display: inline-flex;
    flex: none;
    color: var(--text-3);
  }
  .group {
    flex: none;
    border: none;
    padding: 0 5px;
    height: 16px;
    line-height: 16px;
    border-radius: 8px;
    font-size: 10px;
    font-weight: 700;
    background: var(--accent-20);
    color: var(--accent-text);
    font-variant-numeric: tabular-nums;
  }
  .group.open {
    background: var(--accent);
    color: white;
  }
  .row.cursor.active .group {
    background: rgba(255, 255, 255, 0.25);
    color: inherit;
  }
  .empty {
    position: absolute;
    top: 40%;
    left: 0;
    right: 0;
    text-align: center;
    color: var(--text-3);
    pointer-events: none;
  }
  .info {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 16px;
    text-align: center;
    overflow: hidden;
  }
  .info .name {
    margin-top: 8px;
    font-weight: 600;
    word-break: break-word;
    max-width: 100%;
  }
  .info .muted {
    color: var(--text-2);
    font-size: var(--fs-small);
    font-variant-numeric: tabular-nums;
  }
</style>
