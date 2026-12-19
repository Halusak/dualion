<script lang="ts">
  // A newer version is out: what changed and where to download it.
  import { untrack } from 'svelte';
  import { api, type UpdateInfo } from '../../lib/api';
  import { t } from '../../lib/i18n/index.svelte';
  import { settings } from '../../lib/state/settings.svelte';
  import { showError } from '../../lib/state/ui.svelte';
  import Modal from './Modal.svelte';

  let { info, close }: { info: UpdateInfo; close: (r: null) => void } = $props();
  const u = untrack(() => info);

  type Block = { kind: 'h' | 'li' | 'p' | 'quote'; parts: Part[] };
  type Part = { text: string; bold?: boolean; code?: boolean; href?: string };

  /** Inline Markdown: **bold**, `code`, [link](url). Everything stays text (no HTML). */
  function inline(s: string): Part[] {
    const out: Part[] = [];
    const re = /\*\*(.+?)\*\*|`([^`]+)`|\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g;
    let last = 0;
    for (let m = re.exec(s); m; m = re.exec(s)) {
      if (m.index > last) out.push({ text: s.slice(last, m.index) });
      if (m[1] !== undefined) out.push({ text: m[1], bold: true });
      else if (m[2] !== undefined) out.push({ text: m[2], code: true });
      else out.push({ text: m[3], href: m[4] });
      last = re.lastIndex;
    }
    if (last < s.length) out.push({ text: s.slice(last) });
    return out;
  }

  /** The release notes as headings, bullets and paragraphs (tables become plain rows). */
  function blocks(md: string): Block[] {
    const out: Block[] = [];
    for (const raw of md.replace(/\r/g, '').split('\n')) {
      const l = raw.trim();
      if (!l || /^\|?\s*-{3,}/.test(l)) continue;
      // The download table and the title repeat what the dialog says.
      if (/^##\s+Dualion\b/i.test(l)) continue;
      let m: RegExpMatchArray | null;
      if ((m = l.match(/^#{1,6}\s+(.*)$/))) out.push({ kind: 'h', parts: inline(m[1]) });
      else if ((m = l.match(/^[-*]\s+(.*)$/))) out.push({ kind: 'li', parts: inline(m[1]) });
      else if ((m = l.match(/^>\s?(.*)$/))) out.push({ kind: 'quote', parts: inline(m[1]) });
      else if (l.startsWith('|')) {
        const cells = l.split('|').map((c) => c.trim()).filter(Boolean);
        out.push({ kind: 'li', parts: inline(cells.join(' — ')) });
      } else out.push({ kind: 'p', parts: inline(l) });
    }
    return out;
  }

  const notes = blocks(u.notes);

  function open(url: string) {
    api.openUrl(url).catch(showError);
  }

  function download() {
    open(u.url);
    close(null);
  }

  function skip() {
    settings.skipVersion = u.latest;
    close(null);
  }
</script>

{#snippet text(parts: Part[])}
  {#each parts as p, i (i)}
    {#if p.href}
      <button class="link" onclick={() => open(p.href!)}>{p.text}</button>
    {:else if p.code}
      <code>{p.text}</code>
    {:else if p.bold}
      <strong>{p.text}</strong>
    {:else}
      {p.text}
    {/if}
  {/each}
{/snippet}

<Modal title={t('update.title', { version: u.latest })} width={560} onclose={() => close(null)} onsubmit={download}>
  <p class="lead">{t('update.lead', { latest: u.latest, current: u.current })}</p>
  {#if notes.length}
    <div class="notes">
      {#each notes as b, i (i)}
        {#if b.kind === 'h'}
          <h4>{@render text(b.parts)}</h4>
        {:else if b.kind === 'li'}
          <div class="li">{@render text(b.parts)}</div>
        {:else if b.kind === 'quote'}
          <p class="quote">{@render text(b.parts)}</p>
        {:else}
          <p>{@render text(b.parts)}</p>
        {/if}
      {/each}
    </div>
  {/if}
  {#snippet footer()}
    <button class="btn b-extra" onclick={skip}>{t('update.skip')}</button>
    <button class="btn b-cancel" onclick={() => close(null)}>{t('update.later')}</button>
    <button class="btn primary b-primary" onclick={download}>{t('update.download')}</button>
  {/snippet}
</Modal>

<style>
  .lead {
    margin: 0 0 10px;
  }
  .notes {
    max-height: 360px;
    overflow: auto;
    padding: 8px 12px;
    border-radius: var(--r-m);
    background: var(--bg-subtle);
    font-size: 12px;
    line-height: 1.45;
    -webkit-user-select: text;
    user-select: text;
  }
  h4 {
    margin: 10px 0 4px;
    font-size: 12.5px;
  }
  h4:first-child {
    margin-top: 2px;
  }
  p {
    margin: 4px 0;
  }
  .li {
    position: relative;
    padding-left: 14px;
    margin: 3px 0;
  }
  .li::before {
    content: '•';
    position: absolute;
    left: 2px;
    color: var(--text-2);
  }
  .quote {
    color: var(--text-2);
    border-left: 2px solid var(--border-strong);
    padding-left: 8px;
  }
  code {
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    cursor: pointer;
    font: inherit;
  }
</style>
