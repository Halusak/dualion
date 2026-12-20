<script lang="ts">
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import { goHome } from '../lib/actions';
  import { drag } from '../lib/dnd.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { quick } from '../lib/panelKeys.svelte';
  import { app, type SideName } from '../lib/state/app.svelte';
  import { settings } from '../lib/state/settings.svelte';
  import { dialogOpen, errorText, ui } from '../lib/state/ui.svelte';
  import DriveBar from './DriveBar.svelte';
  import ColumnView from './ColumnView.svelte';
  import FileGrid from './FileGrid.svelte';
  import FileList from './FileList.svelte';
  import FilterBar from './FilterBar.svelte';
  import PathBar from './PathBar.svelte';
  import QuickView from './QuickView.svelte';
  import StatusLine from './StatusLine.svelte';
  import TabBar from './TabBar.svelte';

  let { side }: { side: SideName } = $props();

  let root: HTMLElement;
  const sideObj = $derived(app.side(side));
  const tab = $derived(sideObj.tab);
  const active = $derived(app.activeSide === side);
  // Both panels show or hide the tab bar together, so their lists stay aligned.
  const showTabs = $derived(settings.alwaysShowTabs || app.left.tabs.length > 1 || app.right.tabs.length > 1);
  const showQuickView = $derived(app.quickView && !active);
  const dropHere = $derived(drag.active && drag.over?.side === side && !drag.over.entryKey && !drag.over.folder && drag.from !== side);

  // Show the spinner only for slow loads to avoid flicker; name what is
  // happening when it takes longer.
  let slow = $state(false);
  let verySlow = $state(false);
  $effect(() => {
    if (!tab.loading) {
      slow = false;
      verySlow = false;
      return;
    }
    const timers = [setTimeout(() => (slow = true), 180), setTimeout(() => (verySlow = true), 1200)];
    return () => timers.forEach(clearTimeout);
  });

  // Tabs restored from the session load lazily when first shown.
  $effect(() => {
    if (!tab.listing && !tab.loading && !tab.error) void tab.navigate(tab.location);
  });

  // Keyboard focus follows the active panel.
  $effect(() => {
    void ui.dialogs.length;
    if (active && !dialogOpen() && root && !root.contains(document.activeElement)) {
      const el = document.activeElement;
      if (!el || el === document.body || el.closest('[data-side]')) root.focus({ preventScroll: true });
    }
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<section
  role="group"
  aria-label={side}
  class="panel"
  class:active
  class:drop={dropHere}
  class:notabs={!showTabs}
  data-side={side}
  bind:this={root}
  tabindex="0"
  onpointerdown={() => (app.activeSide = side)}
  onfocusin={() => (app.activeSide = side)}
>
  {#if settings.driveBar}
    <DriveBar {side} />
  {/if}
  {#if showTabs}
    <TabBar {side} {active} />
  {/if}
  <PathBar {tab} {side} {active} />

  <div class="body">
    {#if showQuickView}
      <QuickView />
    {:else if tab.error && !tab.listing}
      <div class="state">
        <TriangleAlert size={28} strokeWidth={1.5} />
        <p>{errorText(tab.error)}</p>
        <div class="row">
          <button class="btn" onclick={() => tab.navigate(tab.location)}>{t('panel.retry')}</button>
          <button class="btn" onclick={() => goHome(tab)}>{t('panel.goHome')}</button>
        </div>
      </div>
    {:else}
      {#if tab.view === 'details'}
        <FileList {tab} {side} {active} />
      {:else if tab.view === 'columns'}
        <ColumnView {tab} {side} {active} />
      {:else}
        <FileGrid {tab} {side} {active} />
      {/if}
      {#if tab.listing && tab.visible.length === 0 && !tab.loading && tab.view !== 'columns'}
        <div class="empty">{tab.filter ? t('panel.noMatch') : t('panel.empty')}</div>
      {/if}
      {#if slow}
        <div class="loading" role="status" aria-label={t('panel.loading')}>
          <div class="pill" class:wide={verySlow}>
            <svg class="spinner" viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
              <circle class="track" cx="12" cy="12" r="9" />
              <circle class="arc" cx="12" cy="12" r="9" />
            </svg>
            {#if verySlow}<span>{t('panel.loading')}</span>{/if}
          </div>
        </div>
      {/if}
    {/if}
  </div>

  {#if tab.filterOpen || tab.filter}
    <FilterBar {tab} />
  {/if}
  {#if quick.tab === tab}
    <div class="quick">
      <span class="muted">{t('panel.quickSearch')}:</span>
      <strong>{quick.text}</strong>
    </div>
  {/if}
  <StatusLine {tab} />
</section>

<style>
  .panel {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-panel);
    border-radius: var(--r-l);
    border: 1px solid var(--border);
    overflow: hidden;
    position: relative;
    outline: none;
    margin-bottom: 6px;
  }
  :global(:root[data-platform='windows']) .panel {
    border-radius: var(--r-l);
  }
  .panel.active {
    border-color: var(--border-strong);
  }
  /* Without a tab bar the panel itself carries the accent line. */
  .panel.active.notabs::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    height: 2px;
    background: var(--accent);
    opacity: 0.85;
    pointer-events: none;
  }
  .panel.drop {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
  }
  .state {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    color: var(--text-2);
    padding: 24px;
    text-align: center;
    white-space: pre-line;
  }
  .state .row {
    display: flex;
    gap: 8px;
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
  /* Centered over the list; the old listing stays visible underneath. */
  .loading {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
    z-index: 4;
  }
  .pill {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--bg-elevated) 88%, transparent);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
    box-shadow: var(--shadow-pop);
    color: var(--text-2);
    animation: appear 0.18s ease-out;
  }
  .pill.wide {
    padding-right: 14px;
  }
  .spinner {
    flex: none;
    animation: spin 0.8s linear infinite;
  }
  .spinner circle {
    fill: none;
    stroke-width: 2.5;
  }
  .track {
    stroke: color-mix(in srgb, var(--text-2) 18%, transparent);
  }
  .arc {
    stroke: var(--accent);
    stroke-linecap: round;
    /* A quarter of the circumference (2πr ≈ 56.5). */
    stroke-dasharray: 16 56.5;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes appear {
    from {
      opacity: 0;
      transform: scale(0.9);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation-duration: 2s;
    }
  }
  .quick {
    position: absolute;
    right: 10px;
    bottom: 34px;
    z-index: 5;
    padding: 5px 10px;
    border-radius: var(--r-m);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    display: flex;
    gap: 6px;
  }
</style>
