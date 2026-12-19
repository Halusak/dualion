<script lang="ts">
  import Layers from '@lucide/svelte/icons/layers';
  import { run } from '../lib/commands';
  import { t } from '../lib/i18n/index.svelte';
  import { isMac } from '../lib/platform';
  import { app } from '../lib/state/app.svelte';
  import { settings } from '../lib/state/settings.svelte';

  const active = $derived(app.activeJobs);
  const progress = $derived.by(() => {
    let total = 0;
    let done = 0;
    for (const j of active) {
      total += j.totalBytes || j.totalFiles;
      done += j.totalBytes ? j.doneBytes : j.doneFiles;
    }
    return total > 0 ? Math.min(1, done / total) : 0;
  });
  const waiting = $derived(active.some((j) => j.status === 'waiting'));
  // Follows the toolbar's size and labels.
  const box = $derived(settings.toolbarLarge ? 28 : 22);
  const r = $derived(settings.toolbarLarge ? 11.5 : 9);
  const c = $derived(2 * Math.PI * r);
</script>

<button
  class="icon-btn tb jobs"
  class:on={app.showJobs}
  class:busy={active.length > 0}
  class:waiting
  title={active.length ? t('jobs.running', { count: active.length }) : t('cmd.jobs')}
  onclick={() => run('jobs')}
>
  {#if active.length}
    <span class="ring">
      <svg width={box} height={box} viewBox="0 0 {box} {box}" aria-hidden="true">
        <circle cx={box / 2} cy={box / 2} {r} class="track" />
        <circle cx={box / 2} cy={box / 2} {r} class="bar" stroke-dasharray={c} stroke-dashoffset={c * (1 - progress)} />
      </svg>
      <span class="count" class:large={settings.toolbarLarge}>{active.length}</span>
    </span>
  {:else}
    <Layers size={(isMac ? 17 : 16) + (settings.toolbarLarge ? 5 : 0)} strokeWidth={settings.toolbarLarge ? (isMac ? 1.9 : 1.75) : isMac ? 1.75 : 1.5} />
  {/if}
  {#if settings.toolbarLabels}<span class="cap">{t('tb.jobs')}</span>{/if}
</button>

<style>
  .jobs {
    position: relative;
  }
  svg {
    transform: rotate(-90deg);
  }
  circle {
    fill: none;
    stroke-width: 2.5;
  }
  .track {
    stroke: var(--border-strong);
  }
  .bar {
    stroke: var(--accent);
    stroke-linecap: round;
    transition: stroke-dashoffset 0.25s linear;
  }
  .waiting .bar {
    stroke: var(--warn);
  }
  .ring {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .count {
    position: absolute;
    font-size: 9px;
    font-weight: 700;
    color: var(--text);
  }
  .count.large {
    font-size: 11px;
  }
</style>
