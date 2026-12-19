<script lang="ts">
  import { untrack } from 'svelte';
  import { open as openNative } from '@tauri-apps/plugin-dialog';
  import { api } from '../../lib/api';
  import { DATE_PATTERNS, formatPattern } from '../../lib/format';
  import { LANGUAGES, localeTag, t } from '../../lib/i18n/index.svelte';
  import { index } from '../../lib/state/index.svelte';
  import { showError, toast } from '../../lib/state/ui.svelte';
  import { isMac, isWindows } from '../../lib/platform';
  import { checkForUpdate } from '../../lib/update';
  import { app } from '../../lib/state/app.svelte';
  import { settings } from '../../lib/state/settings.svelte';
  import AboutContent from '../AboutContent.svelte';
  import Modal from './Modal.svelte';
  import RulesEditor from './RulesEditor.svelte';
  import ShortcutsEditor from './ShortcutsEditor.svelte';

  type Section = 'general' | 'appearance' | 'panels' | 'operations' | 'search' | 'rules' | 'tools' | 'ftp' | 'shortcuts' | 'aboutSection';
  let { close, section: initial = 'general' }: { close: (r: null) => void; section?: Section } = $props();

  // svelte-ignore state_referenced_locally
  let section = $state<Section>(initial);
  // Asked for another section while already open (e.g. Help → Donate).
  $effect(() => {
    const el = document.querySelector('[data-dialog="settings"]');
    const go = (e: Event) => {
      const s = (e as CustomEvent<string>).detail as Section;
      if (sections.includes(s)) section = s;
    };
    el?.addEventListener('settings-section', go);
    return () => el?.removeEventListener('settings-section', go);
  });
  const sections: Section[] = ['general', 'appearance', 'panels', 'operations', 'search', 'rules', 'shortcuts', 'tools', 'ftp', 'aboutSection'];
  const ix = $derived(index.status);
  const locale = $derived(localeTag());
  const sampleDate = new Date(2026, 9, 21, 18, 48, 5).getTime();
  let customDate = $state(untrack(() => settings.dateFormat !== 'auto' && !DATE_PATTERNS.includes(settings.dateFormat)));
  function pickDate(v: string) {
    customDate = v === 'custom';
    if (customDate) {
      if (settings.dateFormat === 'auto') settings.dateFormat = DATE_PATTERNS[0];
    } else settings.dateFormat = v;
  }
  let rootsText = $state(untrack(() => settings.index.roots.join('\n')));
  let excludesText = $state(untrack(() => settings.index.excludes ?? index.defaultExcludes).replaceAll(';', '\n'));
  function saveRoots() {
    settings.index.roots = rootsText.split('\n').map((s) => s.trim()).filter(Boolean);
  }
  function saveExcludes() {
    const v = excludesText.split('\n').map((s) => s.trim()).filter(Boolean).join(';');
    settings.index.excludes = v === index.defaultExcludes ? null : v;
  }
  const sem = $derived(index.semantic);
  let semRootsText = $state(untrack(() => settings.semantic.roots.join('\n')));
  let pulling = $state(false);
  async function pull() {
    await pullModel(settings.semantic.model);
  }
  async function pullModel(model: string) {
    pulling = true;
    try {
      await api.semanticPull(model);
    } catch (e) {
      showError(e);
    } finally {
      pulling = false;
    }
  }
  let sitesDir = $state('');
  let importing = $state(false);
  $effect(() => {
    if (section === 'ftp' && !sitesDir) api.vaultDir().then((d) => (sitesDir = d), showError);
  });
  async function changeSitesDir(pick: boolean) {
    const dir = pick ? await openNative({ directory: true, defaultPath: sitesDir || undefined }) : null;
    if (pick && typeof dir !== 'string') return;
    try {
      sitesDir = await api.vaultSetDir(dir);
      settings.sitesDir = dir ?? '';
    } catch (e) {
      showError(e);
    }
  }
  async function importTc() {
    const tcDir = isWindows ? `${app.info.home}\\AppData\\Roaming\\GHISLER\\wcx_ftp.ini` : undefined;
    const f = await openNative({ directory: false, defaultPath: tcDir, filters: [{ name: 'wcx_ftp.ini', extensions: ['ini'] }] });
    if (typeof f !== 'string') return;
    importing = true;
    try {
      const r = await api.sitesImportTc(f);
      if (!r.found) toast(t('settings.tcImportNone'), 'error');
      else {
        const noPw = r.withoutPassword ? ' ' + t('settings.tcImportNoPw', { n: r.withoutPassword }) : '';
        toast(t('settings.tcImportDone', { added: r.added, found: r.found }) + noPw, 'info', 6000);
      }
    } catch (e) {
      showError(e);
    } finally {
      importing = false;
    }
  }
  function resetExcludes() {
    settings.index.excludes = null;
    excludesText = index.defaultExcludes.replaceAll(';', '\n');
  }
</script>

<Modal title={t('settings.title')} width={760} modeless name="settings" onclose={() => close(null)}>
  <div class="settings">
    <nav>
      {#each sections as s (s)}
        <button class:on={section === s} onclick={() => (section = s)}>{t(`settings.${s}`)}</button>
      {/each}
      <div class="version muted">Dualion · {t('about.forkLabel')} · {t('settings.about', { version: app.info.version })}</div>
    </nav>
    <div class="pane">
      {#if section === 'general'}
        <label class="row">
          <span>{t('settings.language')}</span>
          <select class="input" bind:value={settings.lang}>
            <option value="auto">{t('settings.languageAuto')}</option>
            {#each LANGUAGES as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={settings.restoreSession} /> {t('settings.restoreSession')}</label>
        <div class="check-row">
          <label class="check"><input type="checkbox" bind:checked={settings.checkUpdates} /> {t('settings.checkUpdates')}</label>
          <button class="btn small" onclick={() => checkForUpdate(true)}>{t('cmd.checkUpdate')}</button>
        </div>
        <label class="row">
          <span>{t('settings.typeAhead')}</span>
          <select class="input" bind:value={settings.typeAhead}>
            <option value="jump">{t('typeAhead.jump')}</option>
            <option value="filter">{t('typeAhead.filter')}</option>
          </select>
        </label>
      {:else if section === 'appearance'}
        <label class="row">
          <span>{t('settings.theme')}</span>
          <select class="input" bind:value={settings.theme}>
            <option value="system">{t('settings.themeSystem')}</option>
            <option value="light">{t('settings.themeLight')}</option>
            <option value="dark">{t('settings.themeDark')}</option>
          </select>
        </label>
        <label class="row">
          <span>{t('settings.density')}</span>
          <select class="input" bind:value={settings.density}>
            <option value="compact">{t('density.compact')}</option>
            <option value="normal">{t('density.normal')}</option>
            <option value="comfortable">{t('density.comfortable')}</option>
          </select>
        </label>
        <label class="row">
          <span>{t('settings.fontSize')}</span>
          <select class="input" bind:value={settings.fontSize}>
            <option value={0}>{t('auto')}</option>
            {#each [11, 12, 13, 14, 15, 16, 17, 18, 20] as s (s)}<option value={s}>{s} px</option>{/each}
          </select>
        </label>
        <label class="row">
          <span>{t('settings.fontWeight')}</span>
          <select class="input" bind:value={settings.fontWeight}>
            <option value={400}>{t('fontWeight.regular')}</option>
            <option value={350}>{t('fontWeight.semilight')}</option>
            <option value={300}>{t('fontWeight.light')}</option>
          </select>
        </label>
        <label class="row">
          <span>{t('settings.uiScale')}</span>
          <select class="input" bind:value={settings.uiScale}>
            {#each [90, 100, 110, 125, 150, 175, 200] as s (s)}<option value={s}>{s} %</option>{/each}
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={settings.stripedRows} /> {t('settings.stripedRows')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.toolbarLarge} /> {t('settings.toolbarLarge')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.toolbarLabels} /> {t('settings.toolbarLabels')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.toolbarColors} /> {t('settings.toolbarColors')}</label>
        <label class="row">
          <span>{t('settings.sizeFormat')}</span>
          <select class="input" bind:value={settings.sizeFormat}>
            <option value="auto">{t('size.auto')}</option>
            <option value="binary">{t('size.binary')}</option>
            <option value="decimal">{t('size.decimal')}</option>
            <option value="bytes">{t('size.bytes')}</option>
          </select>
        </label>
        <label class="row">
          <span>{t('settings.dateFormat')}</span>
          <select class="input" value={customDate ? 'custom' : settings.dateFormat} onchange={(e) => pickDate(e.currentTarget.value)}>
            <option value="auto">{t('date.auto')} ({new Intl.DateTimeFormat(locale, { dateStyle: 'short', timeStyle: 'short' }).format(sampleDate)})</option>
            {#each DATE_PATTERNS as p (p)}<option value={p}>{formatPattern(sampleDate, p)}</option>{/each}
            <option value="custom">{t('date.custom')}</option>
          </select>
        </label>
        {#if customDate}
          <label class="row">
            <span></span>
            <input class="input" bind:value={settings.dateFormat} spellcheck="false" title={t('date.tokens')} />
          </label>
          <small class="muted">{t('date.tokens')} · {formatPattern(sampleDate, settings.dateFormat, true)}</small>
        {/if}
        <label class="check"><input type="checkbox" bind:checked={settings.toolbar} /> {t('settings.toolbar')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.functionBar} /> {t('settings.functionBar')}</label>
      {:else if section === 'panels'}
        <label class="check"><input type="checkbox" bind:checked={settings.showHidden} /> {t('settings.showHidden')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.showUp} /> {t('settings.showUp')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.alwaysShowTabs} /> {t('settings.alwaysShowTabs')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.tabDriveLetter} /> {t('settings.tabDriveLetter')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.tabDblClickClose} /> {t('settings.tabDblClickClose')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.driveBar} /> {t('settings.driveBar')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.metaColumns} /> {t('settings.metaColumns')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.groupFiles} /> {t('settings.groupFiles')}</label>
        <label class="row">
          <span>{t('settings.nameLines')}</span>
          <select class="input" bind:value={settings.nameLines}>
            <option value={1}>{t('settings.nameLines1')}</option>
            <option value={2}>{t('settings.nameLinesN', { n: 2 })}</option>
            <option value={3}>{t('settings.nameLinesN', { n: 3 })}</option>
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={settings.showAttrs} /> {t('col.attrs')}</label>
        <label class="check sub"><input type="checkbox" bind:checked={settings.attrsNumeric} disabled={!settings.showAttrs} /> {t(isWindows ? 'settings.attrsNumericWin' : 'settings.attrsNumeric')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.syncColumns} /> {t('settings.syncColumns')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.unmarkOnTabSwitch} /> {t('settings.unmarkOnTabSwitch')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.unmarkAfterDrop} /> {t('settings.unmarkAfterDrop')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.rightClickSelect} /> {t('settings.rightClickSelect')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.unmarkAfterOpen} /> {t('settings.unmarkAfterOpen')}</label>
        <label class="row">
          <span>{t('settings.thumbSize')}</span>
          <select class="input" bind:value={settings.thumbSize}>
            {#each [96, 128, 160, 200, 256] as s (s)}<option value={s}>{s} px</option>{/each}
          </select>
        </label>
      {:else if section === 'operations'}
        <label class="check"><input type="checkbox" bind:checked={settings.confirmCopy} /> {t('settings.confirmCopy')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.progressDialog} /> {t('settings.progressDialog')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.confirmDelete} /> {t('settings.confirmDelete')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.useTrash} /> {t('settings.useTrash')}</label>
        <label class="check"><input type="checkbox" bind:checked={settings.verify} /> {t('settings.verify')}</label>
      {:else if section === 'shortcuts'}
        <ShortcutsEditor />
      {:else if section === 'aboutSection'}
        <AboutContent />
      {:else if section === 'search'}
        <label class="check"><input type="checkbox" bind:checked={settings.index.enabled} /> {t('settings.indexEnabled')}</label>
        <small class="muted">{t('settings.indexHint')}</small>
        {#if settings.index.enabled}
          <div class="status">
            {#if ix.state === 'scanning' && !ix.ready}
              {t('find.building', { dirs: ix.scannedDirs.toLocaleString(locale) })}
            {:else}
              {t('settings.indexStats', { files: ix.files.toLocaleString(locale), dirs: ix.dirs.toLocaleString(locale) })}
              {#if ix.state === 'scanning'} · {t('find.updating')}…{/if}
              {#if ix.metaTotal > ix.metaDone} · {t('settings.indexMeta', { done: ix.metaDone.toLocaleString(locale), total: ix.metaTotal.toLocaleString(locale) })}{/if}
            {/if}
            <button class="btn" onclick={() => api.indexRescan()}>{t('cmd.rescanIndex')}</button>
          </div>
          <label class="col">
            <span>{t('settings.indexRoots')}</span>
            <textarea class="input" rows="3" bind:value={rootsText} onchange={saveRoots} placeholder={app.info.home} spellcheck="false"></textarea>
            <small class="muted">{t('settings.indexRootsHint')}</small>
          </label>
          <label class="col">
            <span>{t('settings.indexExcludes')}</span>
            <textarea class="input" rows="4" bind:value={excludesText} onchange={saveExcludes} spellcheck="false"></textarea>
            <span class="hint-row">
              <small class="muted">{t('settings.indexExcludesHint')}</small>
              <button class="btn" onclick={resetExcludes}>{t('settings.reset')}</button>
            </span>
          </label>
          <label class="check"><input type="checkbox" bind:checked={settings.index.hidden} /> {t('settings.indexHidden')}</label>
          <label class="check"><input type="checkbox" bind:checked={settings.index.skipCloud} /> {t('settings.indexSkipCloud')}</label>
          <small class="muted">{t('settings.indexCloudHint', { dirs: index.cloudRoots.length ? index.cloudRoots.join(', ') : '—' })}</small>
          <label class="check"><input type="checkbox" bind:checked={settings.index.meta} /> {t('settings.indexMetaToggle')}</label>
        {/if}
        <h4>{t('sem.title')}</h4>
        <label class="check"><input type="checkbox" bind:checked={settings.semantic.enabled} /> {t('sem.enabled')}</label>
        <small class="muted">{t('sem.hint')}</small>
        {#if settings.semantic.enabled}
          <div class="status">
            <span>
              {#if sem.state === 'unavailable'}{t('sem.unavailable')}
              {:else if sem.state === 'missingModel'}{t('sem.missing', { model: settings.semantic.model })}
              {:else if sem.state === 'indexing'}{t('sem.indexing', { done: sem.done.toLocaleString(locale), total: sem.total.toLocaleString(locale) })}
              {:else if sem.state === 'error'}{sem.error}
              {:else if sem.state === 'ready'}{t('sem.ready', { n: sem.files.toLocaleString(locale) })}
              {:else}…{/if}
            </span>
            {#if sem.state === 'missingModel'}
              <button class="btn" disabled={pulling} onclick={pull}>{pulling ? t('sem.pulling') : t('sem.pull')}</button>
            {:else if sem.state === 'unavailable'}
              <button class="btn" onclick={() => api.openUrl('https://ollama.com/download')}>ollama.com</button>
            {:else}
              <button class="btn" onclick={() => api.semanticRebuild()}>{t('sem.rebuild')}</button>
            {/if}
          </div>
          <label class="row"><span>{t('sem.model')}</span><input class="input" bind:value={settings.semantic.model} list="sem-models" spellcheck="false" /></label>
          <datalist id="sem-models">
            {#each ['embeddinggemma', 'bge-m3', 'nomic-embed-text', 'all-minilm', ...sem.models] as m (m)}<option value={m}></option>{/each}
          </datalist>
          <label class="row"><span>{t('sem.endpoint')}</span><input class="input" bind:value={settings.semantic.endpoint} spellcheck="false" /></label>
          <label class="col">
            <span>{t('sem.roots')}</span>
            <textarea class="input" rows="2" bind:value={semRootsText} onchange={() => (settings.semantic.roots = semRootsText.split('\n').map((s) => s.trim()).filter(Boolean))} spellcheck="false"></textarea>
          </label>
          <label class="row">
            <span>{t('sem.assistant')}</span>
            <span class="with-btn">
              <input class="input" bind:value={settings.semantic.assistantModel} list="sem-chat" spellcheck="false" />
              {#if settings.semantic.assistantModel && !sem.models.some((m) => m === settings.semantic.assistantModel || m.split(':')[0] === settings.semantic.assistantModel)}
                <button class="btn" disabled={pulling} onclick={() => pullModel(settings.semantic.assistantModel)}>{pulling ? t('sem.pulling') : t('sem.pull')}</button>
              {/if}
            </span>
          </label>
          <datalist id="sem-chat">{#each ['gemma3:4b', 'gemma3:1b', 'qwen2.5:3b', 'llama3.2:3b'] as m (m)}<option value={m}></option>{/each}</datalist>
          <small class="muted">{t('sem.assistantHint')}</small>
          <label class="check"><input type="checkbox" bind:checked={settings.semantic.images} /> {t('sem.images')}</label>
          {#if settings.semantic.images}
            <label class="row"><span>{t('sem.vision')}</span><input class="input" bind:value={settings.semantic.visionModel} spellcheck="false" /></label>
          {/if}
        {/if}
      {:else if section === 'rules'}
        <RulesEditor />
      {:else if section === 'tools'}
        <label class="col">
          <span>{t('settings.editor')}</span>
          <input class="input" bind:value={settings.editor} placeholder={isMac ? 'TextEdit, Visual Studio Code…' : 'notepad.exe, code…'} spellcheck="false" />
          <small class="muted">{t('settings.editorHint')}</small>
        </label>
        <label class="col">
          <span>{t('settings.terminal')}</span>
          <input class="input" bind:value={settings.terminal} placeholder={isMac ? 'Terminal' : 'wt.exe'} spellcheck="false" />
          <small class="muted">{t(isMac ? 'settings.terminalHintMac' : 'settings.terminalHintWin')}</small>
        </label>
      {:else if section === 'ftp'}
        <label class="col">
          <span>{t('settings.sitesDir')}</span>
          <span class="with-btn">
            <input class="input" value={sitesDir} readonly spellcheck="false" />
            <button class="btn" onclick={() => changeSitesDir(true)}>{t('settings.sitesDirChange')}</button>
            {#if settings.sitesDir}<button class="btn" onclick={() => changeSitesDir(false)}>{t('settings.sitesDirDefault')}</button>{/if}
          </span>
          <small class="muted">{t('settings.sitesDirHint')}</small>
        </label>
        <h4>{t('settings.tcImport')}</h4>
        <div><button class="btn" disabled={importing} onclick={importTc}>{t('settings.tcImportBtn')}</button></div>
        <small class="muted">{t('settings.tcImportHint')}</small>
      {/if}
    </div>
  </div>
  {#snippet footer()}
    <button class="btn primary b-primary" onclick={() => close(null)}>{t('close')}</button>
  {/snippet}
</Modal>

<style>
  .check-row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .check.sub {
    margin-left: 22px;
  }
  .settings {
    display: grid;
    grid-template-columns: 170px 1fr;
    gap: 18px;
    min-height: 440px;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  nav button {
    text-align: left;
    padding: 6px 10px;
    border: none;
    border-radius: var(--r-s);
    background: transparent;
    color: var(--text);
  }
  nav button:hover {
    background: var(--bg-hover);
  }
  nav button.on {
    background: var(--cursor-bg);
    color: var(--cursor-fg);
  }
  .version {
    margin-top: auto;
    font-size: 11px;
    padding: 6px 10px;
  }
  .pane {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .row {
    display: grid;
    grid-template-columns: 180px 1fr;
    align-items: center;
    gap: 10px;
  }
  h4 {
    margin: 12px 0 0;
    font-size: 13px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 10px;
    justify-content: space-between;
    padding: 8px 10px;
    border-radius: var(--r-m);
    background: var(--bg-subtle);
    font-size: 12px;
  }
  .hint-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  textarea {
    font-family: var(--font-mono);
    font-size: 12px;
    resize: vertical;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  small {
    font-size: 11px;
  }
  .with-btn {
    display: flex;
    gap: 6px;
  }
  .with-btn .input {
    flex: 1;
  }
</style>
