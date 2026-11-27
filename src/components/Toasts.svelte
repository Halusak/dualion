<script lang="ts">
  import X from '@lucide/svelte/icons/x';
  import { t } from '../lib/i18n/index.svelte';
  import { dismissToast, ui } from '../lib/state/ui.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each ui.toasts as toast (toast.id)}
    <div class="toast" class:error={toast.kind === 'error'} class:act={!!toast.action}>
      <span>{toast.text}</span>
      {#if toast.action}
        {@const a = toast.action}
        <button
          class="btn small primary"
          onclick={() => {
            dismissToast(toast.id);
            a.run();
          }}>{a.label}</button
        >
        <button class="icon-btn close" title={t('close')} onclick={() => dismissToast(toast.id)}><X size={14} /></button>
      {/if}
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 48px;
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    z-index: 100;
    pointer-events: none;
  }
  .toast {
    max-width: 560px;
    padding: 8px 14px;
    border-radius: var(--r-m);
    background: var(--bg-elevated);
    color: var(--text);
    box-shadow: var(--shadow-pop);
    white-space: pre-line;
    text-align: center;
    animation: in 0.18s ease-out;
  }
  .toast.act {
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
    padding: 6px 6px 6px 14px;
  }
  .toast .close {
    width: 22px;
    height: 22px;
  }
  .toast.error {
    border-left: 3px solid var(--danger);
  }
  @keyframes in {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }
</style>
