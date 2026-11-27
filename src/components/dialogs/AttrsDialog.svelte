<script lang="ts" module>
  export interface AttrTarget {
    path: string;
    isDir: boolean;
    attrs: number;
  }
</script>

<script lang="ts">
  // Changing permissions (macOS / Linux) or attributes (Windows) of the
  // marked items: files and folders each get their own settings, and the
  // change can go through everything inside the folders.
  import { untrack } from 'svelte';
  import { api } from '../../lib/api';
  import { octal } from '../../lib/format';
  import { t } from '../../lib/i18n/index.svelte';
  import { baseName } from '../../lib/paths';
  import { isWindows } from '../../lib/platform';
  import { showError } from '../../lib/state/ui.svelte';
  import Modal from './Modal.svelte';

  let { targets, close }: { targets: AttrTarget[]; close: (changed: boolean) => void } = $props();

  /** 1 = set everywhere, 0 = cleared everywhere, -1 = mixed (left as it is). */
  type State = 1 | 0 | -1;

  // Windows: read-only, hidden, system, archive. Unix: owner / group / others × r w x.
  const winBits = [
    { bit: 0x1, label: 'attr.readonly' },
    { bit: 0x2, label: 'attr.hidden' },
    { bit: 0x4, label: 'attr.system' },
    { bit: 0x20, label: 'attr.archive' },
  ];
  const who = ['attr.owner', 'attr.group', 'attr.others'];
  const what = ['attr.read', 'attr.write', 'attr.exec'];
  const unixBit = (row: number, col: number) => 1 << (8 - (row * 3 + col));
  const SPECIAL = [0o4000, 0o2000, 0o1000];
  const allBits = isWindows ? winBits.map((b) => b.bit) : [...SPECIAL, ...Array.from({ length: 9 }, (_, i) => 1 << (8 - i))];

  function initial(list: AttrTarget[]): Record<number, State> {
    const s: Record<number, State> = {};
    for (const bit of allBits) {
      const on = list.filter((x) => x.attrs & bit).length;
      s[bit] = !list.length ? -1 : on === list.length ? 1 : on === 0 ? 0 : -1;
    }
    return s;
  }

  // The dialog works with the items it was opened for.
  const items = untrack(() => targets);
  const files = items.filter((x) => !x.isDir);
  const dirs = items.filter((x) => x.isDir);
  let fileBits = $state(initial(files));
  let dirBits = $state(initial(dirs));
  let recursive = $state(false);
  let busy = $state(false);

  const showFiles = $derived(files.length > 0 || recursive);
  const showDirs = dirs.length > 0;

  /** Octal value when no permission bit is mixed. */
  function octalOf(bits: Record<number, State>): string {
    if (allBits.some((b) => bits[b] === -1 && !SPECIAL.includes(b))) return '';
    return octal(allBits.reduce((m, b) => (bits[b] === 1 ? m | b : m), 0));
  }

  function setOctal(bits: Record<number, State>, text: string) {
    const v = text.trim();
    if (!/^[0-7]{3,4}$/.test(v)) return;
    const n = parseInt(v, 8);
    for (const b of allBits) {
      // Three digits leave setuid / setgid / sticky as they are.
      if (SPECIAL.includes(b) && v.length === 3) continue;
      bits[b] = n & b ? 1 : 0;
    }
  }

  /** Mixed → on → off → on…; a bit that started mixed can go back to "leave as it is". */
  function toggle(bits: Record<number, State>, start: Record<number, State>, bit: number) {
    const s = bits[bit];
    bits[bit] = s === -1 ? 1 : s === 1 ? 0 : start[bit] === -1 ? -1 : 1;
  }

  const fileStart = initial(files);
  const dirStart = initial(dirs);

  function change(bits: Record<number, State>) {
    let set = 0;
    let clear = 0;
    for (const b of allBits) {
      if (bits[b] === 1) set |= b;
      else if (bits[b] === 0) clear |= b;
    }
    return set || clear ? { set, clear } : null;
  }

  async function apply() {
    busy = true;
    try {
      await api.setAttrs(
        items.map((x) => x.path),
        showFiles ? change(fileBits) : null,
        showDirs ? change(dirBits) : null,
        recursive,
      );
      close(true);
    } catch (e) {
      showError(e);
      // Some items may have changed: the panel reloads anyway.
      close(true);
    } finally {
      busy = false;
    }
  }

  const title = items.length === 1 ? `${t(isWindows ? 'attr.titleWin' : 'attr.title')}: ${baseName(items[0].path)}` : t(isWindows ? 'attr.titleNWin' : 'attr.titleN', { n: items.length });
</script>

{#snippet box(bits: Record<number, State>, start: Record<number, State>, bit: number, label: string)}
  <label class="check" title={bits[bit] === -1 ? t('attr.mixed') : undefined}>
    <input
      type="checkbox"
      checked={bits[bit] === 1}
      {@attach (el: HTMLInputElement) => {
        el.indeterminate = bits[bit] === -1;
        el.checked = bits[bit] === 1;
      }}
      onclick={(e) => {
        e.preventDefault();
        toggle(bits, start, bit);
      }}
    />
    {label}
  </label>
{/snippet}

{#snippet editor(heading: string, bits: Record<number, State>, start: Record<number, State>)}
  <fieldset>
    <legend>{heading}</legend>
    {#if isWindows}
      <div class="win">
        {#each winBits as b (b.bit)}{@render box(bits, start, b.bit, t(b.label))}{/each}
      </div>
    {:else}
      <div class="grid">
        <span></span>
        {#each what as w (w)}<span class="head">{t(w)}</span>{/each}
        {#each who as row, r (row)}
          <span class="head">{t(row)}</span>
          {#each what as col, c (col)}
            <span class="cell">{@render box(bits, start, unixBit(r, c), '')}</span>
          {/each}
        {/each}
      </div>
      <label class="num">
        <span>{t('attr.octal')}</span>
        <input
          class="input mono"
          value={octalOf(bits)}
          placeholder={t('attr.mixedShort')}
          maxlength="4"
          spellcheck="false"
          oninput={(e) => setOctal(bits, e.currentTarget.value)}
        />
      </label>
    {/if}
  </fieldset>
{/snippet}

<Modal {title} width={isWindows ? 420 : 460} onclose={() => close(false)} onsubmit={apply}>
  <div class="body">
    {#if showDirs}{@render editor(t('attr.folders'), dirBits, dirStart)}{/if}
    {#if showFiles}{@render editor(t(recursive && !files.length ? 'attr.filesInside' : 'attr.files'), fileBits, fileStart)}{/if}
    {#if showDirs}
      <label class="check"><input type="checkbox" bind:checked={recursive} /> {t('attr.recursive')}</label>
    {/if}
    <p class="muted hint">{t('attr.hint')}</p>
  </div>
  {#snippet footer()}
    <button class="btn b-cancel" onclick={() => close(false)}>{t('cancel')}</button>
    <button class="btn primary b-primary" disabled={busy} onclick={apply}>{t('attr.apply')}</button>
  {/snippet}
</Modal>

<style>
  .body {
    display: grid;
    gap: 12px;
  }
  fieldset {
    border: 1px solid var(--border);
    border-radius: var(--r-m);
    padding: 8px 12px 12px;
    margin: 0;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 16px;
  }
  legend {
    padding: 0 4px;
    font-weight: 600;
  }
  .grid {
    display: grid;
    grid-template-columns: auto repeat(3, 64px);
    gap: 6px 4px;
    align-items: center;
  }
  .head {
    font-size: 12px;
    color: var(--text-2);
  }
  .grid > .head:nth-child(-n + 4) {
    text-align: center;
  }
  .cell {
    display: flex;
    justify-content: center;
  }
  .win {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 16px;
    flex: 1;
  }
  .num {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-2);
  }
  .num .input {
    width: 72px;
    text-align: center;
  }
  .hint {
    font-size: 11px;
    margin: 0;
  }
</style>
