<!--
  Lifetime stats of another member, opened from the user context menu.
  The server only reveals stats of users who are currently opted in; a
  denial arrives as a `stats-not-available` error frame shown inline.
-->
<script lang="ts">


  import { onMount, onDestroy } from 'svelte';
  import { chat } from '#lib/stores/chat.ts';
  import { stats, statsSnapshot } from '#lib/stores/stats.ts';
  import UserStatsPanel from '#lib/components/UserStatsPanel.svelte';
  import type { Message } from '#lib/types.ts';
  import { modalFocus } from '#lib/focus.ts';
  import { t } from '#lib/i18n/index.ts';

  interface Props {
    open: boolean;
    user: string | null;
    close: () => void;
  }

  let { open, user, close }: Props = $props();

  let unavailable = $state(false);
  let requestedFor: string | null = $state(null);

  $effect(() => {
    if (open && user && requestedFor !== user) {
      requestedFor = user;
      unavailable = false;
      stats.fetchStats(user);
    }
  });
  $effect(() => {
    if (!open) {
      requestedFor = null;
      unavailable = false;
    }
  });

  let snapshot = $derived($statsSnapshot && user && $statsSnapshot.user === user ? $statsSnapshot : null);

  function handleServerError(msg: Message) {
    if (open && msg.message === 'stats-not-available') {
      unavailable = true;
    }
  }

  onMount(() => chat.on('error', handleServerError));
  onDestroy(() => chat.off('error', handleServerError));

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      close();
    }
  }

  function handleOverlayKeydown(event: KeyboardEvent) {
    // Keyboard activation of the focused backdrop only; keystrokes inside
    // the modal content (inputs, buttons) bubble here and must not close it.
    if (event.target !== event.currentTarget) return;
    if (event.key === 'Enter' || event.key === ' ') {
      close();
    }
  }
</script>

{#if open && user}
  <div class="modal-overlay" onclick={close} onkeydown={handleOverlayKeydown} role="dialog" aria-modal="true" aria-labelledby="user-stats-title" tabindex="-1">
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div {@attach modalFocus} class="modal-content" onclick={(event) => event.stopPropagation()} onkeydown={handleKeydown} role="document" tabindex="0">
      <div class="modal-header">
        <h2 id="user-stats-title">{t('userStatsModal.title', { name: user })}</h2>
        <button class="icon-btn close-btn" onclick={close} aria-label={t('userStatsModal.closeStats')}>
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <line x1="18" y1="6" x2="6" y2="18"></line>
            <line x1="6" y1="6" x2="18" y2="18"></line>
          </svg>
        </button>
      </div>

      <div class="modal-body">
        {#if unavailable}
          <p class="unavailable">
            {t('userStatsModal.unavailable', { name: user })}
          </p>
        {:else if snapshot}
          <UserStatsPanel {snapshot} />
        {:else}
          <p class="unavailable">{t('userStatsModal.loadingStats')}</p>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .modal-overlay {
    position: fixed;
    inset: 0;
    background: var(--color-overlay);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-5);
    z-index: var(--z-modal);
  }

  .modal-content {
    background: var(--color-surface-elevated);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    border: 1px solid var(--color-surface-outline);
    width: min(640px, 94vw);
    max-height: min(640px, 86vh);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5);
    border-bottom: 1px solid var(--color-surface-outline);
  }

  .modal-header h2 {
    font-size: var(--text-lg);
  }

  .modal-body {
    flex: 1;
    min-height: 0;
    padding: var(--space-5);
    overflow-y: auto;
  }

  .unavailable {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-md);
  }
</style>
