<!--
  Sliding side panel for secondary conversations: message threads and direct
  messages share this layout (header, scrolling message list, reply input).
  The `emphasize` callback marks messages to highlight — the thread root or
  the viewer's own DMs.
-->
<script lang="ts">

  import type { Message } from '#lib/types.ts';
  import { onDestroy, untrack } from 'svelte';
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { renderMarkdown } from '#lib/markdown.ts';
  import { emojifyHtml } from '#lib/emoji.ts';
  import { customEmojis } from '#lib/stores/customEmojis.ts';
  import { displayNames } from '#lib/stores/profiles.ts';
  import { selectedServer } from '#lib/stores/servers.ts';
  import { httpBaseFromWs, serverFileUrl } from '#lib/server-url.ts';
  import { formatFullTimestamp, formatShortTime } from '#lib/chat/helpers.ts';
  import { drafts } from '#lib/stores/drafts.ts';
  import UserAvatar from '#lib/components/UserAvatar.svelte';
  import FileImage from './FileImage.svelte';
  import { saveSealedFile } from '#lib/upload.ts';
  import MentionSuggestions from './MentionSuggestions.svelte';
  import { t } from '#lib/i18n/index.ts';

  interface Props {
    title: string;
    kind?: 'thread' | 'dm';
    messages?: Message[];
    emptyText?: string;
    placeholder?: string;
    onSend: (text: string) => void;
    onClose: () => void;
    /** Where unsent text is parked while another conversation is open —
     *  `dmDraft(peer)` or `threadDraft(rootId)` from `stores/drafts.ts`. */
    draftKey: string;
    emphasize?: (msg: Message) => boolean;
    /** DMs: the peer's identity key changed and is not yet trusted. */
    keyWarning?: boolean;
    /** DMs: accept the peer's changed key after out-of-band verification. */
    onTrustKey?: () => void;
    /** DMs: show the conversation's key fingerprint for verification. */
    onVerify?: () => void;
    /** DMs: ring the peer; the button is hidden without it. */
    onCall?: () => void;
    /** DMs: which messages the viewer may edit and delete (their own). */
    canModify?: (msg: Message) => boolean;
    onEdit?: (msg: Message) => void;
    onDelete?: (msg: Message) => void;
  }

  let {
    title,
    kind = 'thread',
    messages = [],
    emptyText = t('conversationPanel.empty'),
    placeholder = t('conversationPanel.reply'),
    onSend,
    onClose,
    draftKey,
    emphasize = () => false,
    keyWarning = false,
    onTrustKey,
    onVerify,
    onCall,
    canModify = () => false,
    onEdit,
    onDelete
  }: Props = $props();

  let draft = $state('');
  let input: HTMLInputElement | undefined = $state();
  let mentions: MentionSuggestions | undefined = $state();
  /* The conversation this panel's `draft` belongs to. One instance serves
     every thread and DM — the `{#if}` around it stays true when the peer
     changes — so the text has to move with the key, or a sentence meant for
     one peer quietly becomes a sentence addressed to the next. */
  let openKey = '';

  $effect(() => {
    const key = draftKey;
    // untrack: `draft` is written here, and must not become a dependency
    // that re-runs this on every keystroke.
    untrack(() => {
      if (key === openKey) return;
      drafts.park(openKey, draft);
      openKey = key;
      draft = drafts.take(key);
    });
  });

  /* Closing the panel is leaving the conversation, not abandoning the text. */
  onDestroy(() => drafts.park(openKey, draft));

  let httpBase = $derived($selectedServer ? httpBaseFromWs($selectedServer) : '');

  function submit() {
    const trimmed = draft.trim();
    if (trimmed === '') return;
    onSend(trimmed);
    draft = '';
  }
</script>

<aside
  class="panel"
  aria-label={t(kind === 'dm' ? 'conversationPanel.directMessages' : 'conversationPanel.thread')}
  transition:fly={{ x: 48, duration: 160, easing: cubicOut }}
>
  <header>
    <span class="title">
      {#if kind === 'dm'}
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/></svg>
      {:else}
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
      {/if}
      {title}
    </span>
    <span class="header-actions">
      {#if onCall}
        <button type="button" class="icon-btn" onclick={onCall} title={t('calls.call', { name: title })} aria-label={t('calls.call', { name: title })}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"/></svg>
        </button>
      {/if}
      {#if kind === 'dm'}
        <button
          type="button"
          class="icon-btn lock"
          onclick={onVerify}
          title={t('conversationPanel.endToEndEncrypted')}
          aria-label={t('conversationPanel.verifyEncryptionKeys')}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>
        </button>
      {/if}
      <button type="button" class="icon-btn" onclick={onClose} aria-label={t('conversationPanel.closePanel')}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
      </button>
    </span>
  </header>

  {#if keyWarning}
    <div class="key-warning" role="alert">
      <p>
        {t('conversationPanel.keyChanged', { name: title })}
      </p>
      <div class="key-warning-actions">
        <button type="button" class="btn btn-ghost" onclick={onVerify}>{t('conversationPanel.showFingerprint')}</button>
        <button type="button" class="btn btn-danger" onclick={onTrustKey}>{t('conversationPanel.trustNewKey')}</button>
      </div>
    </div>
  {/if}

  <div class="messages">
    {#each messages as msg (msg.id)}
      {const imageUrl = $derived(serverFileUrl(msg.image, httpBase))}
      {const attachmentUrl = $derived(msg.attachment ? serverFileUrl(msg.attachment.url, httpBase) : null)}
      <div class={['entry', { emphasized: emphasize(msg) }]}>
        <div class="entry-meta">
          <UserAvatar name={(kind === 'dm' ? msg.from : msg.user) ?? '?'} size="sm" />
          <span class="username">{$displayNames((kind === 'dm' ? msg.from : msg.user) ?? '?')}</span>
          <span class="timestamp" title={formatFullTimestamp(msg)}>{formatShortTime(msg)}</span>
          {#if msg.edited}
            <span class="edited">{t('conversationPanel.edited')}</span>
          {/if}
          {#if canModify(msg)}
            <span class="entry-actions">
              {#if msg.text && !msg.decryptFailed}
                <button type="button" class="icon-btn" onclick={() => onEdit?.(msg)} aria-label={t('conversationPanel.editMessage')} title={t('conversationPanel.editMessage')}>
                  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
                </button>
              {/if}
              <button type="button" class="icon-btn danger" onclick={() => onDelete?.(msg)} aria-label={t('conversationPanel.deleteMessage')} title={t('conversationPanel.deleteMessage')}>
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h18"/><path d="M19 6l-1 14H6L5 6"/><path d="M10 11v6M14 11v6"/><path d="M9 6V4h6v2"/></svg>
              </button>
            </span>
          {/if}
        </div>
        <div class="entry-text">
          {#if msg.decryptFailed}
            <span class="undecryptable">{t('conversationPanel.thisMessageCouldNot')}</span>
          {:else if msg.text}
            {@html emojifyHtml(renderMarkdown(msg.text), $customEmojis, httpBase)}
          {:else if imageUrl && msg.spoiler}
            <span class="spoiler spoiler-media" role="button" tabindex="0" aria-label={t('conversationPanel.spoilerImageSelectTo')}>
              <FileImage url={imageUrl} fileKey={msg.imageKey} />
            </span>
          {:else if imageUrl}
            <FileImage url={imageUrl} fileKey={msg.imageKey} />
          {:else if msg.attachment && attachmentUrl}
            {const attachment = $derived(msg.attachment)}
            <a
              href={attachmentUrl}
              target="_blank"
              rel="noopener noreferrer"
              onclick={(event) => {
                if (attachment.key === undefined) return;
                event.preventDefault();
                void saveSealedFile(attachmentUrl, attachment.name, attachment.key);
              }}
            >
              {attachment.name}
            </a>
          {/if}
        </div>
      </div>
    {:else}
      <p class="empty">{emptyText}</p>
    {/each}
  </div>

  <form class="reply" onsubmit={(event) => { event.preventDefault(); submit(); }}>
    <div class="field">
      <!-- A DM has one other reader, who is notified anyway; only a thread
           — a channel conversation — has anyone to mention. -->
      {#if kind === 'thread'}
        <MentionSuggestions bind:this={mentions} bind:value={draft} field={input} />
      {/if}
      <input
        bind:this={input}
        type="text"
        bind:value={draft}
        {placeholder}
        aria-label={placeholder}
        onkeydown={(event) => mentions?.handleKey(event)}
      />
    </div>
  </form>
</aside>

<style>
  .panel {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 25;
    width: min(360px, 90%);
    display: flex;
    flex-direction: column;
    background: var(--color-surface-elevated);
    border-left: 1px solid var(--color-surface-outline);
    box-shadow: var(--shadow-md);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3) var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--color-surface-outline);
    font-weight: 600;
    font-size: var(--text-md);
  }

  .title {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .title svg {
    color: var(--color-primary);
    flex-shrink: 0;
  }

  .header-actions {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    flex-shrink: 0;
  }

  .header-actions .lock {
    color: var(--color-success);
  }

  .key-warning {
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid color-mix(in srgb, var(--color-warning) 45%, transparent);
    background: color-mix(in srgb, var(--color-warning) 12%, transparent);
  }

  .key-warning p {
    margin: 0 0 var(--space-2);
    font-size: var(--text-sm);
    line-height: 1.5;
    color: var(--color-on-surface);
  }

  .key-warning-actions {
    display: flex;
    gap: var(--space-2);
    justify-content: flex-end;
  }

  .undecryptable {
    font-style: italic;
    color: var(--color-muted);
  }

  .messages {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
  }

  .entry {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--color-surface-raised);
  }

  .entry.emphasized {
    background: var(--color-primary-container);
  }

  .entry-meta {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .entry-meta .username {
    font-weight: 600;
    color: var(--color-on-surface);
    font-size: var(--text-sm);
  }

  .entry-meta .timestamp {
    font-size: var(--text-xs);
    color: var(--color-muted);
    font-family: var(--font-mono);
  }

  .entry-meta .edited {
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  /* Shown on hover and on keyboard focus, so they stay reachable without a
     mouse. */
  .entry-actions {
    margin-left: auto;
    display: inline-flex;
    gap: var(--space-1);
    opacity: 0;
  }

  .entry:hover .entry-actions,
  .entry-actions:focus-within {
    opacity: 1;
  }

  .entry-text {
    color: var(--color-on-surface-variant);
    font-size: var(--text-sm);
    line-height: 1.55;
    overflow-wrap: anywhere;
  }

  .entry-text :global(p) {
    margin: 0;
  }

  .entry-text :global(img.inline-emoji) {
    width: 1.25rem;
    height: 1.25rem;
    object-fit: contain;
    vertical-align: -0.3em;
    margin-top: 0;
  }

  .entry-text :global(img.file-image) {
    max-width: 100%;
    border-radius: var(--radius-sm);
    margin-top: var(--space-1);
  }

  .empty {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-sm);
    text-align: center;
    padding: var(--space-4);
  }

  .reply {
    padding: var(--space-3);
    border-top: 1px solid var(--color-surface-outline);
  }

  /* Anchors the mention list just above the input. */
  .field {
    position: relative;
  }

  .reply input {
    width: 100%;
    border-radius: var(--radius-md);
  }
</style>
