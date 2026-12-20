<script lang="ts">
  // Drive buttons above each panel.
  import Globe from '@lucide/svelte/icons/globe';
  import Plug from '@lucide/svelte/icons/plug';
  import { LogicalPosition } from '@tauri-apps/api/dpi';
  import { Menu, MenuItem, PredefinedMenuItem } from '@tauri-apps/api/menu';
  import { onMount } from 'svelte';
  import { openSite, openSource } from '../lib/actions';
  import { remoteSources, savedSites, warmSources } from '../lib/remote';
  import { run } from '../lib/commands';
  import { formatSize } from '../lib/format';
  import { localeTag, t } from '../lib/i18n/index.svelte';
  import { dpr, isWindows, pathIconUrl } from '../lib/platform';
  import { app, type SideName } from '../lib/state/app.svelte';
  import { settings } from '../lib/state/settings.svelte';
  import { Tab } from '../lib/state/tab.svelte';
  import { showError } from '../lib/state/ui.svelte';
  import { volumeOf, volumes, watchVolumes } from '../lib/state/volumes.svelte';
  import type { Volume } from '../lib/types';

  let { side }: { side: SideName } = $props();
  const tab = $derived(app.side(side).tab);

  onMount(() => {
    warmSources();
    return watchVolumes();
  });

  // Last folder visited on each drive, per panel.
  const lastOnDrive = new Map<string, string>();
  const current = $derived(tab.location.kind === 'local' ? volumeOf(tab.location.path) : undefined);
  $effect(() => {
    if (tab.location.kind === 'local' && current) lastOnDrive.set(current.path, tab.location.path);
  });

  function label(v: Volume): string {
    if (isWindows) return v.path.slice(0, 1).toLowerCase();
    return v.name;
  }

  function title(v: Volume): string {
    const l = localeTag();
    return v.total ? `${v.name} — ${formatSize(v.free, l, settings.sizeFormat)} / ${formatSize(v.total, l, settings.sizeFormat)}` : v.name;
  }

  function go(v: Volume, e: MouseEvent, newTab = false) {
    app.activeSide = side;
    if (newTab) {
      // Middle click: open the drive in a new tab (like links in a browser).
      const s = app.side(side);
      const t = new Tab({ location: { kind: 'local', path: v.path }, view: tab.view, sortKey: tab.sortKey, sortDesc: tab.sortDesc });
      s.addTab(t);
      void t.navigate({ kind: 'local', path: lastOnDrive.get(v.path) ?? v.path }).catch(() => t.navigate({ kind: 'local', path: v.path }));
      return;
    }
    // Clicking the current drive goes to its root; otherwise return to the last folder there.
    const last = current?.path === v.path || e.shiftKey ? undefined : lastOnDrive.get(v.path);
    void tab.navigate({ kind: 'local', path: last ?? v.path }).catch(() => tab.navigate({ kind: 'local', path: v.path }));
  }

  // A menu is being prepared: further clicks must not open more of them.
  let opening = false;

  async function network(e: MouseEvent) {
    app.activeSide = side;
    if (opening) return;
    opening = true;
    try {
      await networkMenu(e.currentTarget as HTMLElement);
    } finally {
      opening = false;
    }
  }

  async function networkMenu(el: HTMLElement) {
    const r = el.getBoundingClientRect();
    const items: (MenuItem | PredefinedMenuItem)[] = [await MenuItem.new({ text: t('net.neighborhood'), action: () => tab.navigate({ kind: 'network' }) })];
    // One separator between groups, never two in a row or at the end.
    let pendingSep = true;
    const add = async (item: MenuItem) => {
      if (pendingSep && items.length) items.push(await PredefinedMenuItem.new({ item: 'Separator' }));
      pendingSep = false;
      items.push(item);
    };
    const group = () => (pendingSep = true);
    const [sites, sources] = await Promise.all([savedSites(), remoteSources()]);
    for (const s of sites) await add(await MenuItem.new({ text: s.name || s.host, action: () => openSite(tab, s.id) }));
    // Android devices, containers and rclone remotes found on this computer.
    const kinds = [
      ['mtp', 'net.mtp'],
      ['adb', 'net.android'],
      ['docker', 'net.docker'],
      ['rclone', 'net.rclone'],
    ] as const;
    for (const [kind, label] of kinds) {
      const list = sources.filter((x) => x.protocol === kind);
      if (!list.length) continue;
      group();
      await add(await MenuItem.new({ text: t(label), enabled: false }));
      for (const src of list) {
        const text = src.detail && src.detail !== src.name ? `${src.name}  (${src.detail})` : src.name;
        await add(await MenuItem.new({ text, action: () => openSource(tab, src) }));
      }
    }
    group();
    for (const v of volumes.list.filter((v) => v.kind === 'network')) await add(await MenuItem.new({ text: v.name, action: () => tab.navigate({ kind: 'local', path: v.path }) }));
    group();
    await add(await MenuItem.new({ text: t('cmd.ftpConnect'), action: () => run('ftpConnect') }));
    const menu = await Menu.new({ items });
    await menu.popup(new LogicalPosition(r.left, r.bottom));
  }

  // Larger with the larger toolbar icons.
  const size = $derived(settings.toolbarLarge ? 24 : 16);
  const px = $derived(Math.round(size * dpr()));
  // Line icons fill their box, unlike the padded shell drive icons, so draw them a bit smaller.
  const netSize = $derived(Math.round(size * 0.85));
</script>

<div class="drives" class:large={settings.toolbarLarge} role="toolbar" aria-label={t(isWindows ? 'place.drivesWin' : 'place.drivesMac')}>
  {#each volumes.list as v (v.path)}
    <button class:on={current?.path === v.path} class:win={isWindows} title={title(v)} tabindex="-1"
      onclick={(e) => go(v, e)}
      onauxclick={(e) => e.button === 1 && go(v, e, true)}
      onmousedown={(e) => e.button === 1 && e.preventDefault()}>
      <img src={pathIconUrl(v.path, px)} alt="" width={size} height={size} draggable="false" />
      <span class="ellipsis">{label(v)}</span>
    </button>
  {/each}
  <span class="sep"></span>
  <button title={t('drives.network')} tabindex="-1" onclick={network}>
    {#if tab.location.kind === 'remote'}<Plug size={netSize} />{:else}<Globe size={netSize} />{/if}
    <span>{t('drives.network')}</span>
  </button>
</div>

<style>
  .drives {
    flex: none;
    display: flex;
    align-items: stretch;
    height: 28px;
    padding: 0;
    overflow-x: auto;
    scrollbar-width: none;
    background: var(--bg-subtle);
    border-bottom: 1px solid var(--border);
  }
  .drives.large {
    height: 36px;
  }
  .drives.large button {
    gap: 6px;
    padding: 0 12px;
    font-size: 13px;
  }
  .drives::-webkit-scrollbar {
    display: none;
  }
  /* Same look as the tab bar: flush segments separated by thin lines. */
  button {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    max-width: 160px;
    padding: 0 10px;
    border: none;
    border-right: 1px solid var(--border);
    border-radius: 0;
    background: transparent;
    color: var(--text-2);
    font-size: 12px;
  }
  button.win span {
    font-weight: 600;
    text-transform: lowercase;
  }
  button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  button.on {
    background: var(--bg-panel);
    color: var(--text);
    font-weight: 600;
  }
  .sep {
    flex: 1;
  }
  img {
    flex: none;
  }
</style>
