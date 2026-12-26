<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { ask } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { api } from './lib/api';
  import { buildMenu, handleKey, isTextTarget, run, runFromMenu } from './lib/commands';
  import { dropPaths } from './lib/dnd.svelte';
  import { useAppearance } from './lib/appearance.svelte';
  import { checkAfterStart } from './lib/update';
  import { t } from './lib/i18n/index.svelte';
  import { panelKey, quick } from './lib/panelKeys.svelte';
  import { baseName, locKey, sameLoc } from './lib/paths';
  import { isMac } from './lib/platform';
  import { app, restoreSession, sessionSnapshot } from './lib/state/app.svelte';
  import { applySettings, settings, type Settings } from './lib/state/settings.svelte';
  import { extraWatch, notifyDirChange } from './lib/state/changes.svelte';
  import { dialogOpen, openDialog, toast, ui } from './lib/state/ui.svelte';
  import { journalLabel, pushHistory } from './lib/state/history.svelte';
  import { indexConfig, semanticConfig, startIndex } from './lib/state/index.svelte';
  import type { Answer, JobDone, JobSnapshot, RuleActivity } from './lib/types';
  import ConflictDialog from './components/dialogs/ConflictDialog.svelte';
  import JobErrorDialog from './components/dialogs/JobErrorDialog.svelte';
  import DragGhost from './components/DragGhost.svelte';
  import FunctionBar from './components/FunctionBar.svelte';
  import JobsPanel from './components/JobsPanel.svelte';
  import MenuBar from './components/MenuBar.svelte';
  import Panel from './components/Panel.svelte';
  import Toasts from './components/Toasts.svelte';
  import Toolbar from './components/Toolbar.svelte';

  const root = document.documentElement;
  useAppearance();

  if (import.meta.env.DEV) {
    // Test hook for driving the UI from the dev tools (stripped from production builds).
    (window as unknown as Record<string, unknown>).__dualion = { app, settings, run, ui };
  }

  // Native menu (macOS) follows language and check-mark state. Other
  // platforms draw their menu bar in the window (MenuBar.svelte).
  let lastMenu = '';
  $effect(() => {
    if (!app.ready || !isMac) return;
    const spec = buildMenu();
    const json = JSON.stringify(spec);
    if (json === lastMenu) return;
    lastMenu = json;
    void api.setMenu(spec).catch((e) => console.warn('menu', e));
  });

  // Semantic search follows its settings (debounced: fields are typed).
  let semTimer: ReturnType<typeof setTimeout>;
  $effect(() => {
    if (!app.ready) return;
    const cfg = semanticConfig();
    clearTimeout(semTimer);
    semTimer = setTimeout(() => void api.semanticConfigure(cfg).catch(() => {}), 800);
  });

  // Folder rules follow their settings.
  $effect(() => {
    if (!app.ready) return;
    const cfg = JSON.parse(JSON.stringify({ enabled: settings.rules.enabled, rules: settings.rules.list }));
    void api.rulesConfigure(cfg).catch(() => {});
  });

  // File index follows its settings (debounced: roots are edited as text).
  let indexTimer: ReturnType<typeof setTimeout>;
  $effect(() => {
    if (!app.ready) return;
    const cfg = indexConfig();
    clearTimeout(indexTimer);
    indexTimer = setTimeout(() => void api.indexConfigure(cfg), 600);
  });

  // Watch the folders on screen for external changes.
  $effect(() => {
    if (!app.ready) return;
    const dirs = app
      .visibleTabs()
      .map((t) => t.location)
      .filter((l) => l.kind === 'local')
      .map((l) => (l as { path: string }).path);
    // Folders shown beside the current one (column view).
    const extra = Object.values(extraWatch).flat();
    void api.watchDirs([...new Set([...dirs, ...extra])]);
  });

  // Persist settings and session (debounced).
  let settingsTimer: ReturnType<typeof setTimeout>;
  $effect(() => {
    const snap = JSON.stringify(settings);
    if (!app.ready) return;
    clearTimeout(settingsTimer);
    settingsTimer = setTimeout(() => void api.storeSave('settings', JSON.parse(snap)), 400);
  });
  let sessionTimer: ReturnType<typeof setTimeout>;
  $effect(() => {
    const snap = sessionSnapshot();
    if (!app.ready) return;
    clearTimeout(sessionTimer);
    sessionTimer = setTimeout(() => void api.storeSave('session', snap), 800);
  });

  // Job prompts (conflicts, errors) open as dialogs. `promptSeq` tells a new
  // question from a snapshot that still carries the one just answered, so the
  // second conflict of an operation opens even if its snapshot arrives while
  // the first dialog is still up.
  const openPrompts = new SvelteSet<number>();
  const answeredSeq = new Map<number, number>();
  async function showPrompt(job: JobSnapshot) {
    const p = job.prompt!;
    const answer = await openDialog<Answer>(p.kind === 'conflict' ? ConflictDialog : JobErrorDialog, { job, prompt: p });
    answeredSeq.set(job.id, job.promptSeq);
    await api.jobAnswer(job.id, answer ?? { action: 'cancel' }).catch(() => {});
  }
  $effect(() => {
    for (const j of app.jobs) {
      if (j.prompt && j.promptSeq !== answeredSeq.get(j.id) && !openPrompts.has(j.id)) {
        openPrompts.add(j.id);
        void showPrompt(j).finally(() => openPrompts.delete(j.id));
      }
    }
  });

  // Splitter
  let panelsEl: HTMLElement;
  function startSplit(e: PointerEvent) {
    const rect = panelsEl.getBoundingClientRect();
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      settings.split = Math.min(0.85, Math.max(0.15, (ev.clientX - rect.left) / rect.width));
    };
    const up = () => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', up);
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', up);
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || dialogOpen() || e.isComposing) return;
    if (isTextTarget(e.target)) {
      handleKey(e);
      return;
    }
    // While typing a quick-search name, Backspace/Esc/arrows belong to it.
    if (quick.tab === app.panel && panelKey(e, app.panel)) {
      e.preventDefault();
      return;
    }
    if (handleKey(e)) return;
    if (panelKey(e, app.panel)) {
      e.preventDefault();
    }
  }

  async function confirmQuit() {
    const ok = await ask(t('close.message'), {
      title: t('close.title'),
      kind: 'warning',
      okLabel: t('close.quit'),
      cancelLabel: t('cancel'),
    });
    if (ok) await api.exit();
  }

  onMount(() => {
    const unlisteners: Promise<() => void>[] = [];
    // Menu accelerators reach every window: file commands must not run here
    // while the Operations window has the focus.
    let focused = true;
    unlisteners.push(getCurrentWindow().onFocusChanged((e) => (focused = e.payload)));
    unlisteners.push(
      listen<string>('menu', (e) => {
        if (runFromMenu(e.payload, dialogOpen() || !focused) && !focused && e.payload !== 'jobsWindow') void getCurrentWindow().setFocus();
      }),
    );
    unlisteners.push(listen<JobSnapshot[]>('jobs', (e) => (app.jobs = e.payload)));
    unlisteners.push(
      listen<JobDone>('job-done', (e) => {
        answeredSeq.delete(e.payload.id);
        const u = e.payload.undo ?? [];
        if (u.length) {
          const kind = { copy: 'copied', move: 'moved', delete: 'trashed', pack: 'packed', extract: 'extracted' }[e.payload.op];
          pushHistory({ label: journalLabel(kind, u), actions: u });
        }
        for (const tab of app.visibleTabs()) {
          if (e.payload.touched.some((l) => sameLoc(l, tab.location))) void tab.reload();
        }
        notifyDirChange(e.payload.touched.map(locKey));
      }),
    );
    unlisteners.push(
      listen<RuleActivity>('rules-activity', (e) => {
        const a = e.payload;
        if (a.error) toast(`${a.rule}: ${a.error}`, 'error');
        else if (a.undo.length) pushHistory({ label: `${t('rules.applied', { rule: a.rule })}: ${baseName(a.from)}`, actions: a.undo });
      }),
    );
    unlisteners.push(
      listen<string[]>('fs-changed', (e) => {
        const keys = new Set(e.payload.map((p) => locKey({ kind: 'local', path: p })));
        for (const tab of app.visibleTabs()) if (keys.has(locKey(tab.location))) void tab.reload();
        notifyDirChange(keys);
      }),
    );
    unlisteners.push(
      listen<{ session: string; name: string; error: string | null }>('remote-edit-uploaded', (e) => {
        const u = e.payload;
        if (u.error) return toast(`${t('remoteEdit.failed', { name: u.name })}: ${u.error}`, 'error');
        toast(t('remoteEdit.uploaded', { name: u.name }));
        for (const tab of app.visibleTabs()) if (tab.location.kind === 'remote' && tab.location.session === u.session) void tab.reload();
      }),
    );
    unlisteners.push(
      listen('network-changed', () => {
        // Background discovery found other computers: refresh open Network places.
        for (const tab of app.visibleTabs()) if (tab.location.kind === 'network' && !tab.location.host) void tab.reload();
      }),
    );
    unlisteners.push(listen('close-requested', () => void confirmQuit()));
    unlisteners.push(
      getCurrentWebview().onDragDropEvent((ev) => {
        if (ev.payload.type === 'drop') dropPaths(ev.payload.paths, ev.payload.position);
      }),
    );

    (async () => {
      try {
        app.info = await api.appInfo();
        root.dataset.effects = app.info.effects;
        applySettings(await api.storeLoad<Partial<Settings>>('settings').catch(() => null));
        await restoreSession();
        app.jobs = await api.jobsList();
        await startIndex();
      } finally {
        app.ready = true;
        checkAfterStart();
        const w = getCurrentWindow();
        await w.show();
        await w.setFocus();
      }
    })();

    window.addEventListener('keydown', onKeydown);
    // Native look: no browser context menu outside our own handlers.
    const noMenu = (e: MouseEvent) => {
      if (!isTextTarget(e.target)) e.preventDefault();
    };
    window.addEventListener('contextmenu', noMenu);
    // Mouse side buttons: back / forward in the panel under the pointer.
    let pointerAt: Element | null = null;
    let sideAt = 0;
    const track = (e: PointerEvent) => (pointerAt = e.target as Element | null);
    const sideNav = (back: boolean, over: Element | null) => {
      if (dialogOpen()) return;
      const side = over?.closest?.('[data-side]')?.getAttribute('data-side');
      if (side === 'left' || side === 'right') app.activeSide = side;
      void (back ? app.panel.back() : app.panel.forward());
    };
    const sideButton = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      // Never let the web view navigate its own history.
      e.preventDefault();
      if (e.type !== 'mouseup') return;
      sideAt = performance.now();
      sideNav(e.button === 3, e.target as Element | null);
    };
    window.addEventListener('pointermove', track, { passive: true });
    window.addEventListener('mousedown', sideButton, true);
    window.addEventListener('mouseup', sideButton, true);
    // macOS reports them natively (before the page would): act unless the page got them too.
    unlisteners.push(
      listen<string>('mouse-side', (ev) => {
        setTimeout(() => {
          if (performance.now() - sideAt > 250) sideNav(ev.payload === 'back', pointerAt);
        }, 60);
      }),
    );
    return () => {
      window.removeEventListener('keydown', onKeydown);
      window.removeEventListener('contextmenu', noMenu);
      window.removeEventListener('pointermove', track);
      window.removeEventListener('mousedown', sideButton, true);
      window.removeEventListener('mouseup', sideButton, true);
      for (const u of unlisteners) void u.then((f) => f());
    };
  });
</script>

<div class="shell" class:mac={isMac}>
  {#if !isMac}
    <MenuBar />
  {/if}
  {#if settings.toolbar}
    <Toolbar />
  {:else if isMac}
    <div class="drag-strip" data-tauri-drag-region></div>
  {/if}
  <main class="panels" bind:this={panelsEl} style="--split: {settings.split}">
    <Panel side="left" />
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="splitter" onpointerdown={startSplit} ondblclick={() => (settings.split = 0.5)}></div>
    <Panel side="right" />
  </main>
  {#if settings.functionBar}
    <FunctionBar />
  {/if}
  {#if app.showJobs}
    <JobsPanel />
  {/if}
</div>

{#each ui.dialogs as d (d.id)}
  {@const C = d.component}
  <C {...d.props} close={d.close} />
{/each}

<Toasts />
<DragGhost />

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg-window);
  }
  .drag-strip {
    height: 28px;
    flex: none;
  }
  .panels {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: calc((100% - 5px) * var(--split)) 5px 1fr;
    padding: 0 6px;
  }
  .mac .panels {
    padding: 0 8px;
  }
  .splitter {
    cursor: col-resize;
    position: relative;
  }
  .splitter::after {
    content: '';
    position: absolute;
    inset: 30% 2px;
    border-radius: 2px;
  }
  .splitter:hover::after {
    background: var(--border-strong);
  }
</style>
