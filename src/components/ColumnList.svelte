<script lang="ts">
  // One read-only column of the column view: a folder above the current one
  // (with the way down highlighted) or the folder under the cursor. Items carry
  // no data-key; folders are drop targets of their own (data-drop-loc). A click
  // opens an item, dragging carries it elsewhere.
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import { drag, dropAttr } from '../lib/dnd.svelte';
  import { childLoc, locKey } from '../lib/paths';
  import { isWindows } from '../lib/platform';
  import { sideItemPointerDown } from '../lib/pointer';
  import type { SideName } from '../lib/state/app.svelte';
  import { settings } from '../lib/state/settings.svelte';
  import { NAME_LINE_H, nameLines, rowHeight } from '../lib/theme';
  import { F, type Entry, type Location } from '../lib/types';
  import FileIcon from './FileIcon.svelte';

  let {
    side,
    entries,
    location,
    selected = null,
    label,
    preview = false,
    onPick,
  }: {
    side: SideName;
    entries: Entry[];
    location: Location;
    selected?: string | null;
    label?: (e: Entry) => string;
    preview?: boolean;
    onPick: (e: Entry) => void;
  } = $props();

  let viewport: HTMLDivElement;
  let scrollTop = $state(0);
  let height = $state(300);

  const lines = $derived(nameLines());
  const rowH = $derived(rowHeight(settings.density, isWindows) + (lines - 1) * NAME_LINE_H);
  const start = $derived(Math.max(0, Math.floor(scrollTop / rowH) - 10));
  const end = $derived(Math.min(entries.length, Math.ceil((scrollTop + height) / rowH) + 10));
  const slice = $derived(entries.slice(start, end));

  // Bring the highlighted folder into view (centred, as Finder does).
  $effect(() => {
    const i = selected === null ? -1 : entries.findIndex((e) => e.key === selected);
    if (!viewport || i < 0) return;
    const top = i * rowH;
    if (top < viewport.scrollTop || top + rowH > viewport.scrollTop + height) viewport.scrollTop = Math.max(0, top - height / 2);
  });
</script>

<div
  class="col"
  class:preview
  bind:this={viewport}
  bind:clientHeight={height}
  onscroll={() => (scrollTop = viewport.scrollTop)}
  style="--row-h: {rowH}px; --lines: {lines}"
>
  <div class="spacer" style="height: {entries.length * rowH}px">
    {#each slice as e, i (e.key)}
      {@const index = start + i}
      {@const target = e.isDir ? childLoc(location, e) : null}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div
        class="row"
        class:sel={e.key === selected}
        class:hidden-file={(e.flags & F.HIDDEN) !== 0}
        class:drop={target && drag.active && drag.over?.side === side && drag.over.folderKey === locKey(target)}
        data-drop-loc={dropAttr(target)}
        style="top: {index * rowH}px"
        title={e.name}
        onpointerdown={(ev) => sideItemPointerDown(ev, side, location, e, () => onPick(e))}
      >
        <FileIcon entry={e} {location} size={16} />
        <span class="label" class:wrap={lines > 1}>{label ? label(e) : e.name}</span>
        {#if e.isDir}<ChevronRight size={13} class="chev" />{/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .col {
    height: 100%;
    overflow-y: auto;
    overflow-x: hidden;
    position: relative;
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
    cursor: default;
  }
  .preview .row {
    color: var(--text-list-2);
  }
  .row:not(.sel):hover {
    background: var(--bg-hover);
  }
  /* The folder on the way to the current one: the cursor colour, dimmed. */
  .row.sel {
    background: var(--cursor-bg-inactive);
    color: var(--cursor-fg-inactive);
  }
  .row.drop {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .row.hidden-file .label,
  .row.hidden-file :global(img) {
    opacity: 0.55;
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
</style>
