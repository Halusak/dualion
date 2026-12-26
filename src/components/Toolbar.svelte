<script lang="ts">
  import ArrowUp from '@lucide/svelte/icons/arrow-up';
  import ChevronLeft from '@lucide/svelte/icons/chevron-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Columns3 from '@lucide/svelte/icons/columns-3';
  import Eye from '@lucide/svelte/icons/eye';
  import EyeOff from '@lucide/svelte/icons/eye-off';
  import GitCompare from '@lucide/svelte/icons/git-compare';
  import Image from '@lucide/svelte/icons/image';
  import LayoutGrid from '@lucide/svelte/icons/layout-grid';
  import List from '@lucide/svelte/icons/list';
  import PackageOpen from '@lucide/svelte/icons/package-open';
  import PackagePlus from '@lucide/svelte/icons/package-plus';
  import PanelRight from '@lucide/svelte/icons/panel-right';
  import PencilLine from '@lucide/svelte/icons/pencil-line';
  import RotateCw from '@lucide/svelte/icons/rotate-cw';
  import Rows3 from '@lucide/svelte/icons/rows-3';
  import Search from '@lucide/svelte/icons/search';
  import Server from '@lucide/svelte/icons/server';
  import Settings from '@lucide/svelte/icons/settings';
  import SquareTerminal from '@lucide/svelte/icons/square-terminal';
  import FavoritesBar from './FavoritesBar.svelte';
  import { run, shortcutOf } from '../lib/commands';
  import { t } from '../lib/i18n/index.svelte';
  import { isMac, shortcutLabel } from '../lib/platform';
  import { app } from '../lib/state/app.svelte';
  import { settings } from '../lib/state/settings.svelte';
  import type { ViewMode } from '../lib/types';
  import JobsIndicator from './JobsIndicator.svelte';

  const sw = $derived(settings.toolbarLarge ? (isMac ? 1.9 : 1.75) : isMac ? 1.75 : 1.5);
  const size = $derived((isMac ? 17 : 16) + (settings.toolbarLarge ? 5 : 0));

  function tip(label: string, cmd: string) {
    const k = shortcutOf(cmd);
    return k ? `${t(label)} (${shortcutLabel(k)})` : t(label);
  }

  const tab = $derived(app.panel);
  const views: { mode: ViewMode; cmd: string; label: string; icon: typeof List }[] = [
    { mode: 'details', cmd: 'viewDetails', label: 'cmd.viewDetails', icon: Rows3 },
    { mode: 'list', cmd: 'viewList', label: 'cmd.viewList', icon: List },
    { mode: 'icons', cmd: 'viewIcons', label: 'cmd.viewIcons', icon: LayoutGrid },
    { mode: 'thumbs', cmd: 'viewThumbs', label: 'cmd.viewThumbs', icon: Image },
    { mode: 'columns', cmd: 'viewColumns', label: 'cmd.viewColumns', icon: Columns3 },
  ];

  type Btn = { cmd: string; label: string; short: string; icon: typeof List; color?: string };
  const nav: Btn[] = [
    { cmd: 'back', label: 'cmd.back', short: 'tb.back', icon: ChevronLeft },
    { cmd: 'forward', label: 'cmd.forward', short: 'tb.forward', icon: ChevronRight },
    { cmd: 'parent', label: 'cmd.parent', short: 'tb.parent', icon: ArrowUp },
    { cmd: 'refresh', label: 'cmd.refresh', short: 'tb.refresh', icon: RotateCw, color: 'blue' },
  ];
  const tools: Btn[] = [
    { cmd: 'search', label: 'cmd.search', short: 'tb.search', icon: Search, color: 'blue' },
    { cmd: 'multiRename', label: 'cmd.multiRename', short: 'tb.multiRename', icon: PencilLine, color: 'purple' },
    { cmd: 'compareDirs', label: 'cmd.compareDirs', short: 'tb.compare', icon: GitCompare, color: 'teal' },
    { cmd: 'pack', label: 'cmd.pack', short: 'tb.pack', icon: PackagePlus, color: 'orange' },
    { cmd: 'unpack', label: 'cmd.unpack', short: 'tb.unpack', icon: PackageOpen, color: 'green' },
    { cmd: 'terminal', label: 'cmd.terminal', short: 'tb.terminal', icon: SquareTerminal, color: 'gray' },
    { cmd: 'ftpConnect', label: 'cmd.ftpConnect', short: 'tb.ftp', icon: Server, color: 'indigo' },
  ];
  function disabled(cmd: string) {
    if (cmd === 'back') return !tab.canGoBack;
    if (cmd === 'forward') return !tab.canGoForward;
    if (cmd === 'parent') return !tab.listing?.parent;
    return false;
  }
</script>

{#snippet button(b: Btn, on = false, icon: typeof List = b.icon)}
  {@const Icon = icon}
  <button class="icon-btn tb {b.color ?? ''}" class:on title={tip(b.label, b.cmd)} disabled={disabled(b.cmd)} onclick={() => run(b.cmd)}>
    <Icon {size} strokeWidth={sw} />
    {#if settings.toolbarLabels}<span class="cap">{t(b.short)}</span>{/if}
  </button>
{/snippet}

<header class="toolbar" class:mac={isMac} class:labels={settings.toolbarLabels} class:large={settings.toolbarLarge} class:colors={settings.toolbarColors} data-tauri-drag-region>
  <div class="lead" data-tauri-drag-region></div>
  <div class="actions" data-tauri-drag-region>
    <div class="group">
      {#each nav as b (b.cmd)}{@render button(b)}{/each}
    </div>

    <div class="view">
      <div class="segmented" role="radiogroup">
        {#each views as v (v.mode)}
          {@const Icon = v.icon}
          <button class:on={tab.view === v.mode} role="radio" aria-checked={tab.view === v.mode} title={tip(v.label, v.cmd)} onclick={() => run(v.cmd)}>
            <Icon size={size - 1} strokeWidth={sw} />
          </button>
        {/each}
      </div>
      {#if settings.toolbarLabels}<span class="cap">{t('tb.view')}</span>{/if}
    </div>

    <div class="group">
      {@render button({ cmd: 'toggleHidden', label: 'cmd.toggleHidden', short: 'tb.hidden', icon: Eye, color: 'yellow' }, settings.showHidden, settings.showHidden ? Eye : EyeOff)}
      {@render button({ cmd: 'quickView', label: 'cmd.quickView', short: 'tb.quickView', icon: PanelRight, color: 'teal' }, app.quickView)}
    </div>

    <div class="group">
      {#each tools as b (b.cmd)}{@render button(b)}{/each}
    </div>
    <span class="divider" aria-hidden="true"></span>
    <FavoritesBar />
  </div>

  <div class="trail" data-tauri-drag-region>
    <JobsIndicator />
    {@render button({ cmd: 'settings', label: 'cmd.settings', short: 'tb.settings', icon: Settings })}
  </div>
</header>

<style>
  .toolbar {
    height: var(--toolbar-h);
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px 0 var(--chrome-left);
    background: var(--bg-chrome);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }
  .lead {
    display: none;
  }
  .trail {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 2px;
    align-self: stretch;
  }
  /* macOS: actions centred in the unified title bar, like Finder/Safari. */
  .toolbar.mac {
    display: flex;
    padding: 2px 10px 0 0;
  }
  .toolbar.mac .lead {
    display: block;
    align-self: stretch;
    min-width: var(--chrome-left);
    flex: none;
  }
  .toolbar.mac .trail {
    margin-left: 0;
  }
  .group {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .divider {
    width: 1px;
    height: 18px;
    flex: none;
    background: var(--border-strong);
  }
  .segmented {
    display: flex;
    align-items: center;
    padding: 2px;
    gap: 2px;
    border-radius: calc(var(--r-s) + 2px);
    background: var(--bg-subtle);
  }
  .segmented button {
    width: 30px;
    height: 24px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: var(--r-s);
    background: transparent;
    color: var(--text-2);
    padding: 0;
  }
  .segmented button:hover {
    color: var(--text);
  }
  .segmented button.on {
    background: var(--bg-panel);
    color: var(--text);
    box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.18);
  }
  :global(:root[data-theme='dark']) .segmented button.on {
    background: rgba(255, 255, 255, 0.16);
  }
  .view {
    display: flex;
    flex-direction: column;
    align-items: center;
  }

  /* Larger icons */
  .toolbar.large :global(.tb) {
    width: 36px;
    height: 36px;
  }
  .toolbar.large .segmented button {
    width: 36px;
    height: 30px;
  }

  /* Labels under the icons */
  .toolbar.labels {
    height: auto;
    min-height: var(--toolbar-h);
    padding-top: 4px;
    padding-bottom: 4px;
  }
  .toolbar.labels :global(.tb) {
    width: auto;
    min-width: 44px;
    height: auto;
    padding: 3px 4px 2px;
    flex-direction: column;
    gap: 2px;
  }
  .toolbar :global(.cap) {
    font-size: 10.5px;
    line-height: 1.1;
    color: var(--text-2);
    white-space: nowrap;
  }
  .toolbar.large :global(.cap) {
    font-size: 11.5px;
  }
  .view .cap {
    margin-top: 2px;
  }
  .toolbar :global(.tb:disabled .cap) {
    opacity: 0.6;
  }

  /* Coloured icons: each kind of action has its own colour. */
  .toolbar.colors .tb.blue { --tb-c: #1f6fe0; }
  .toolbar.colors .tb.purple { --tb-c: #8a3fd1; }
  .toolbar.colors .tb.teal { --tb-c: #0b8f8f; }
  .toolbar.colors .tb.orange { --tb-c: #d9730d; }
  .toolbar.colors .tb.green { --tb-c: #23913f; }
  .toolbar.colors .tb.gray { --tb-c: #4b5563; }
  .toolbar.colors .tb.indigo { --tb-c: #4f5bd5; }
  .toolbar.colors .tb.yellow { --tb-c: #b38600; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.blue { --tb-c: #6aa8ff; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.purple { --tb-c: #c08cff; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.teal { --tb-c: #4fd1c5; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.orange { --tb-c: #ffa94d; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.green { --tb-c: #5fd27a; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.gray { --tb-c: #c9ced6; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.indigo { --tb-c: #8f9bff; }
  :global(:root[data-theme='dark']) .toolbar.colors .tb.yellow { --tb-c: #ffd43b; }
  .toolbar.colors .tb :global(svg) {
    color: var(--tb-c, inherit);
  }
  .toolbar.colors .tb:disabled :global(svg) {
    color: inherit;
  }
</style>
