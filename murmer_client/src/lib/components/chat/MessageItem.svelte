<!--
  A single chat message row. Group heads render an avatar, username, role and
  timestamp; continuation messages (same author within the grouping window)
  render compactly and reveal their timestamp in the gutter on hover.
  A floating action toolbar (react/reply/forward/remind/edit/pin/save/delete) appears on
  hover or keyboard focus. A forwarded message keeps the forwarder as its
  author and carries the original's attribution above it. A blocked author's
  message collapses to a one-line placeholder until "Show" is pressed.
-->
<script lang="ts">
  import type { AttachmentInfo, ForwardInfo, Message } from '#lib/types.ts';
  import { channels } from '#lib/stores/channels.ts';
  import { roles } from '#lib/stores/roles.ts';
  import { displayNames } from '#lib/stores/profiles.ts';
  import { session } from '#lib/stores/session.ts';
  import { renderMarkdown } from '#lib/markdown.ts';
  import { hideSpoilers } from '#lib/spoilers.ts';
  import { emojifyHtml, isEmojiOnlyText } from '#lib/emoji.ts';
  import {
    ephemeralInfo,
    formatFileSize,
    formatFullTimestamp,
    formatShortTime,
    reactionEntries
  } from '#lib/chat/helpers.ts';
  import { giphyGifUrl } from '#lib/link-preview.ts';
  import { customEmojis, shortcodeToEmoji } from '#lib/stores/customEmojis.ts';
  import { selectedServer } from '#lib/stores/servers.ts';
  import { blockedUsers } from '#lib/stores/blocks.ts';
  import { httpBaseFromWs, serverFileUrl } from '#lib/server-url.ts';
  import LinkPreview from '#lib/components/LinkPreview.svelte';
  import UserAvatar from '#lib/components/UserAvatar.svelte';
  import RoleIcon from '#lib/components/RoleIcon.svelte';
  import AudioAttachment from './AudioAttachment.svelte';
  import FileImage from './FileImage.svelte';
  import { saveSealedFile } from '#lib/upload.ts';
  import PollCard from './PollCard.svelte';
  import { isPlayableAudio } from '#lib/voice-message.ts';
  import { t } from '#lib/i18n/index.ts';


  interface Props {
    message: Message;
    links?: string[];
    continuation?: boolean;
    now: number;
    highlighted?: boolean;
    pinned?: boolean;
    saved?: boolean;
    replyCount?: number;
    canEdit?: boolean;
    canDelete?: boolean;
    /** Someone else's message, which the viewer may flag to moderators. */
    canReport?: boolean;
    onFocusMessage: (id: number) => void;
    onFocusForwarded: (origin: ForwardInfo) => void;
    onReply: (msg: Message) => void;
    onForward: (msg: Message) => void;
    onRemind: (msg: Message) => void;
    onCopyLink: (msg: Message) => void;
    onEdit: (msg: Message) => void;
    onTogglePin: (msg: Message) => void;
    onToggleSave: (msg: Message) => void;
    onDelete: (msg: Message) => void;
    onReport: (msg: Message) => void;
    onOpenEmojiPicker: (id: number, event: MouseEvent) => void;
    onToggleReaction: (id: number, emoji: string, users: string[]) => void;
    onOpenThread: (id: number) => void;
    onOpenProfile: (user: string) => void;
  }

  let {
    message,
    links = [],
    continuation = false,
    now,
    highlighted = false,
    pinned = false,
    saved = false,
    replyCount = 0,
    canEdit = false,
    canDelete = false,
    canReport = false,
    onFocusMessage,
    onFocusForwarded,
    onReply,
    onForward,
    onRemind,
    onCopyLink,
    onEdit,
    onTogglePin,
    onToggleSave,
    onDelete,
    onReport,
    onOpenEmojiPicker,
    onToggleReaction,
    onOpenThread,
    onOpenProfile
  }: Props = $props();

  let messageId = $derived(typeof message.id === 'number' ? message.id : null);
  let blocked = $derived(!!message.user && $blockedUsers.includes(message.user));
  /** Shown for this render only; scrolling it away hides it again. */
  let revealBlocked = $state(false);
  let roleInfo = $derived(message.user ? $roles[message.user] : undefined);
  let reactions = $derived(reactionEntries(message));
  let eInfo = $derived(message.ephemeral ? ephemeralInfo(message, now) : null);
  /* A message that is nothing but a Giphy link renders as the GIF alone;
     the raw URL text would just duplicate it. */
  let textIsOnlyGif =
    $derived(links.length === 1 &&
    giphyGifUrl(links[0]) !== null &&
    typeof message.text === 'string' &&
    /^https?:\/\/\S+$/.test(message.text.trim()));

  let httpBase = $derived($selectedServer ? httpBaseFromWs($selectedServer) : '');
  let imageUrl = $derived(serverFileUrl(message.image, httpBase));
  /* Held to this server's /files/ like images: an attachment card, or a
     voice message the listener presses Play on, would otherwise fetch from
     whatever host the sender wrote and report the reader's address to it. */
  let attachmentUrl = $derived(
    message.attachment ? serverFileUrl(message.attachment.url, httpBase) : null
  );

  /* A sealed attachment is opened here and saved from memory; following the
     link would download the ciphertext the server holds. */
  function openSealedDownload(event: MouseEvent, url: string, attachment: AttachmentInfo) {
    if (attachment.key === undefined) return;
    event.preventDefault();
    void saveSealedFile(url, attachment.name, attachment.key);
  }

  let shortTime = $derived(formatShortTime(message));
  let fullTime = $derived(formatFullTimestamp(message));

  /* Emoji-only messages (no other text) render their emoji enlarged. */
  let emojiOnly = $derived(
    typeof message.text === 'string' &&
      !textIsOnlyGif &&
      isEmojiOnlyText(message.text, $customEmojis)
  );
</script>

{#if blocked && !revealBlocked}
<div class="message blocked-message" data-message-id={messageId ?? undefined} class:highlighted>
  <span class="gutter" aria-hidden="true"></span>
  <span class="blocked-note">
    {t('messageItem.messageFromABlocked')}
    <button type="button" class="btn btn-ghost blocked-show" onclick={() => (revealBlocked = true)}>
      {t('messageItem.show')}
    </button>
  </span>
</div>
{:else}
<div
  class="message"
  class:continuation
  data-message-id={messageId ?? undefined}
  class:highlighted
>
  <div class="gutter">
    {#if !continuation}
      <button
        type="button"
        class="avatar-btn"
        onclick={() => message.user && onOpenProfile(message.user)}
        aria-label={t('messageItem.viewProfile', {
          name: message.user ? $displayNames(message.user) : t('messageItem.unknownUser')
        })}
      >
        <UserAvatar name={message.user ?? '?'} />
      </button>
    {:else}
      <span class="gutter-time" aria-hidden="true" title={fullTime}>{shortTime}</span>
    {/if}
  </div>

  <div class="body">
    {#if message.forwardedFrom}
      {const origin = $derived(message.forwardedFrom)}
      <!-- The jump only exists where the original still does: the source may
           be a channel this reader cannot see, which is the forwarder's doing
           and not something to offer them a dead link to. -->
      {const reachable = $derived($channels.some((channel) => channel.id === origin.channelId))}
      <button
        type="button"
        class="forward-note"
        disabled={!reachable}
        onclick={() => onFocusForwarded(origin)}
        title={t(reachable ? 'messageItem.jumpToOriginal' : 'messageItem.originHidden')}
      >
        <span class="forward-note-arrow" aria-hidden="true">↪</span>
        <span class="forward-note-text">
          {#each t(origin.channel ? 'messageItem.forwardedFromIn' : 'messageItem.forwardedFrom').split(/(\{user\}|\{channel\})/) as part}
            {#if part === '{user}'}
              <span class="forward-note-user">{$displayNames(origin.user)}</span>
            {:else if part === '{channel}'}
              <span class="forward-note-channel">#{origin.channel}</span>
            {:else}{part}{/if}
          {/each}
        </span>
      </button>
    {/if}

    {#if message.replyTo}
      {const reply = $derived(message.replyTo)}
      <button
        type="button"
        class="reply-quote"
        onclick={() => onFocusMessage(reply.id)}
        title={t('messageItem.jumpToReply', { name: $displayNames(reply.user) })}
      >
        <span class="reply-quote-arrow" aria-hidden="true">↪</span>
        <span class="reply-quote-user">{$displayNames(reply.user)}</span>
        <span class="reply-quote-text">{reply.text ? hideSpoilers(reply.text) : t('messageItem.originalMessage')}</span>
      </button>
    {/if}

    {#if !continuation}
      <div class="meta">
        <button
          type="button"
          class="username"
          onclick={() => message.user && onOpenProfile(message.user)}
        >{message.user ? $displayNames(message.user) : message.user}</button>
        {#if roleInfo?.icon}
          <RoleIcon icon={roleInfo.icon} role={roleInfo.iconRole} />
        {/if}
        {#if message.bot}
          <span class="bot-badge">{t('messageItem.bot')}</span>
        {/if}
        {#if roleInfo}
          <span class="role" style={roleInfo.color ? `color: ${roleInfo.color}` : ''}>
            {roleInfo.role}
          </span>
        {/if}
        <span class="timestamp" title={fullTime}>{shortTime}</span>
      </div>
    {/if}

    <span class="content">
      {#if message.decryptPending || message.decryptFailed}
        <span class="undecryptable">
          {message.decryptPending
            ? t('messageItem.decryptPending')
            : t('messageItem.decryptFailed')}
        </span>
      {/if}
      {#if message.text && !textIsOnlyGif}
        <span class="markdown" class:emoji-only={emojiOnly}>
          {@html emojifyHtml(renderMarkdown(message.text), $customEmojis, httpBase)}
        </span>
      {/if}
      {#if message.poll && messageId !== null}
        <PollCard {messageId} poll={message.poll} />
      {/if}
      {#if message.edited}
        <span
          class="edited-badge"
          title={message.editedAt
            ? t('messageItem.editedAt', { date: new Date(message.editedAt).toLocaleString() })
            : t('messageItem.editedTooltip')}
        >
          {t('messageItem.edited')}
        </span>
      {/if}
      {#if links.length > 0}
        <div class="link-previews">
          {#each links as link (link)}
            <LinkPreview url={link} />
          {/each}
        </div>
      {/if}
      {#if imageUrl && message.spoiler}
        <span class="spoiler spoiler-media" role="button" tabindex="0" aria-label={t('messageItem.spoilerImageSelectTo')}>
          <FileImage url={imageUrl} fileKey={message.imageKey} />
        </span>
      {:else if imageUrl}
        <FileImage url={imageUrl} fileKey={message.imageKey} />
      {/if}
      {#if message.attachment && attachmentUrl && isPlayableAudio(message.attachment.name)}
        <AudioAttachment url={attachmentUrl} name={message.attachment.name} fileKey={message.attachment.key} />
      {/if}
      {#if message.attachment && attachmentUrl}
        {const attachment = $derived(message.attachment)}
        <a
          class="attachment-card"
          href={attachmentUrl}
          download={attachment.name}
          target="_blank"
          rel="noopener noreferrer"
          onclick={(event) => openSealedDownload(event, attachmentUrl, attachment)}
        >
          <span class="attachment-icon" aria-hidden="true">
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/></svg>
          </span>
          <span class="attachment-details">
            <span class="attachment-name">{message.attachment.name}</span>
            {#if message.attachment.size > 0}
              <span class="attachment-size">{formatFileSize(message.attachment.size)}</span>
            {/if}
          </span>
        </a>
      {/if}
      {#if eInfo}
        <span class="ephemeral-badge" title={eInfo.absolute ?? undefined}>{eInfo.label}</span>
      {/if}
    </span>

    {#if messageId !== null && reactions.length > 0}
      <div class="reactions">
        {#each reactions as reaction (reaction.emoji)}
          {const customEmoji = $derived(shortcodeToEmoji(reaction.emoji, $customEmojis))}
          <button
            class="reaction-chip"
            class:active={reaction.users.includes($session.user ?? '')}
            onclick={() => onToggleReaction(messageId, reaction.emoji, reaction.users)}
            title={reaction.users.join(', ')}
          >
            {#if customEmoji}
              <img class="custom-emoji" src={httpBase + customEmoji.url} alt={reaction.emoji} loading="lazy" />
            {:else}
              <span class="emoji">{reaction.emoji}</span>
            {/if}
            <span class="count">{reaction.users.length}</span>
          </button>
        {/each}
        <button
          class="reaction-chip add"
          onclick={(e) => onOpenEmojiPicker(messageId, e)}
          title={t('messageItem.addReaction')}
        >
          +
        </button>
      </div>
    {/if}

    {#if messageId !== null && replyCount > 0}
      <button
        type="button"
        class="thread-indicator"
        onclick={() => onOpenThread(messageId)}
        title={t('messageItem.openThread')}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
        {replyCount} {replyCount === 1 ? 'reply' : 'replies'}
      </button>
    {/if}
  </div>

  {#if messageId !== null}
    <div class="message-actions">
      <button
        type="button"
        class="message-action"
        onclick={(e) => onOpenEmojiPicker(messageId, e)}
        title={t('messageItem.addReaction')}
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" y1="9" x2="9.01" y2="9"/><line x1="15" y1="9" x2="15.01" y2="9"/></svg>
        <span class="sr-only">{t('messageItem.addReaction')}</span>
      </button>
      <button type="button" class="message-action" onclick={() => onReply(message)} title={t('messageItem.reply')}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/></svg>
        <span class="sr-only">{t('messageItem.reply')}</span>
      </button>
      <button type="button" class="message-action" onclick={() => onForward(message)} title={t('messageItem.forward')}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 17 20 12 15 7"/><path d="M4 18v-2a4 4 0 0 1 4-4h12"/></svg>
        <span class="sr-only">{t('messageItem.forward')}</span>
      </button>
      <button
        type="button"
        class="message-action"
        onclick={() => onRemind(message)}
        title={t('messageItem.remindMeAboutThis')}
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="13" r="8"/><path d="M12 9v4l2.5 2"/><path d="M5 3 2.5 5.5"/><path d="m19 3 2.5 2.5"/></svg>
        <span class="sr-only">{t('messageItem.remindMeAboutThis')}</span>
      </button>
      <button type="button" class="message-action" onclick={() => onCopyLink(message)} title={t('messageItem.copyLink')}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
        <span class="sr-only">{t('messageItem.copyLink')}</span>
      </button>
      {#if canEdit}
        <button type="button" class="message-action" onclick={() => onEdit(message)} title={t('messageItem.editMessage')}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/></svg>
          <span class="sr-only">{t('messageItem.editMessage')}</span>
        </button>
      {/if}
      <button
        type="button"
        class="message-action"
        class:active={pinned}
        onclick={() => onTogglePin(message)}
        title={t(pinned ? 'messageItem.unpin' : 'messageItem.pin')}
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>
        <span class="sr-only">{t(pinned ? 'messageItem.unpin' : 'messageItem.pin')}</span>
      </button>
      <button
        type="button"
        class="message-action"
        class:active={saved}
        onclick={() => onToggleSave(message)}
        title={t(saved ? 'messageItem.unsave' : 'messageItem.save')}
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill={saved ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"/></svg>
        <span class="sr-only">{t(saved ? 'messageItem.unsave' : 'messageItem.save')}</span>
      </button>
      {#if canReport}
        <button type="button" class="message-action" onclick={() => onReport(message)} title={t('messageItem.report')}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><line x1="4" y1="22" x2="4" y2="15"/></svg>
          <span class="sr-only">{t('messageItem.report')}</span>
        </button>
      {/if}
      {#if canDelete}
        <button
          type="button"
          class="message-action danger"
          onclick={() => onDelete(message)}
          title={t('messageItem.deleteMessage')}
        >
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>
          <span class="sr-only">{t('messageItem.deleteMessage')}</span>
        </button>
      {/if}
    </div>
  {/if}
</div>
{/if}

<style>
  /* Two-column grid: fixed gutter (avatar / hover timestamp), then content.
     Group heads get breathing room; continuations stay tight. */
  .message {
    position: relative;
    display: grid;
    grid-template-columns: var(--space-6) minmax(0, 1fr);
    column-gap: var(--space-3);
    padding: var(--space-1) var(--space-4);
    margin-top: var(--space-3);
    border-left: 2px solid transparent;
    /* Isolate layout/style recalculation per message so long histories stay cheap. */
    contain: layout style;
  }

  .blocked-note {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    color: var(--color-muted);
    font-style: italic;
  }

  .blocked-show {
    font-style: normal;
  }

  .message.continuation {
    margin-top: 0;
  }

  .message:hover {
    background: color-mix(in srgb, var(--color-surface-raised) 45%, transparent);
  }

  .message.highlighted {
    background: color-mix(in srgb, var(--color-primary) 10%, transparent);
    border-left-color: var(--color-primary);
  }

  .gutter {
    display: flex;
    justify-content: center;
    padding-top: 2px;
  }

  .gutter-time {
    align-self: start;
    font-size: 0.625rem;
    font-family: var(--font-mono);
    color: var(--color-muted);
    line-height: 1.55rem;
    opacity: 0;
    white-space: nowrap;
  }

  .message:hover .gutter-time,
  .message:focus-within .gutter-time {
    opacity: 1;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .meta {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
  }

  /* The author's name and avatar are buttons opening their profile, styled to
     stay looking like plain text/an avatar. */
  .username {
    font-weight: 600;
    font-size: var(--text-md);
    color: var(--color-on-surface);
    background: none;
    border: none;
    padding: 0;
    font-family: inherit;
    cursor: pointer;
  }

  .username:hover {
    text-decoration: underline;
  }

  .avatar-btn {
    background: none;
    border: none;
    padding: 0;
    display: inline-flex;
    cursor: pointer;
  }

  .timestamp {
    font-size: var(--text-xs);
    color: var(--color-muted);
    font-family: var(--font-mono);
  }

  .role {
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--color-muted);
  }

  .bot-badge {
    display: inline-flex;
    align-items: center;
    align-self: center;
    padding: 0 var(--space-1);
    border-radius: var(--radius-xs);
    font-size: 0.625rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    line-height: 1rem;
    background: var(--color-primary-container);
    color: var(--color-primary);
  }

  /* Sits above the author row: the words below belong to somebody else, and
     that has to read before the name of whoever passed them on. */
  .forward-note {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    /* Only as wide as its own text: it jumps the reader to another channel,
       and the row it sits on is otherwise a full-width invisible target. */
    align-self: flex-start;
    max-width: 100%;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-muted);
    font-size: var(--text-xs);
    cursor: pointer;
    text-align: left;
  }

  .forward-note:disabled {
    cursor: default;
  }

  .forward-note:not(:disabled):hover .forward-note-text {
    color: var(--color-on-surface);
  }

  .forward-note-arrow {
    flex-shrink: 0;
    opacity: 0.7;
  }

  .forward-note-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .forward-note-user,
  .forward-note-channel {
    font-weight: 600;
    color: var(--color-on-surface-variant);
  }

  .reply-quote {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    max-width: 100%;
    padding: var(--space-1) var(--space-2);
    border: none;
    border-left: 2px solid var(--color-outline-strong);
    border-radius: 0 var(--radius-xs) var(--radius-xs) 0;
    background: color-mix(in srgb, var(--color-surface-raised) 55%, transparent);
    color: var(--color-muted);
    font-size: var(--text-sm);
    cursor: pointer;
    text-align: left;
  }

  .reply-quote:hover {
    background: var(--color-surface-raised);
    color: var(--color-on-surface);
  }

  .reply-quote-arrow {
    flex-shrink: 0;
    opacity: 0.7;
  }

  .reply-quote-user {
    flex-shrink: 0;
    font-weight: 600;
    color: var(--color-on-surface-variant);
  }

  .reply-quote-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .content {
    display: block;
    color: var(--color-on-surface-variant);
    font-size: var(--text-md);
    line-height: 1.55;
    overflow-wrap: anywhere;
  }

  .content :global(p) {
    margin: 0;
  }

  .content :global(img.inline-emoji) {
    width: 1.375rem;
    height: 1.375rem;
    object-fit: contain;
    vertical-align: -0.3em;
  }

  .markdown {
    display: block;
  }

  /* Emoji-only messages: enlarge unicode glyphs and custom emoji ~2x. */
  .markdown.emoji-only {
    font-size: 2em;
    line-height: 1.2;
  }

  .markdown.emoji-only :global(img.inline-emoji) {
    width: 2.75rem;
    height: 2.75rem;
    vertical-align: -0.3em;
  }

  .undecryptable {
    font-style: italic;
    color: var(--color-muted);
  }

  .edited-badge {
    margin-left: var(--space-1);
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  .ephemeral-badge {
    display: inline-flex;
    align-items: center;
    margin-top: var(--space-2);
    padding: 0 var(--space-2);
    border-radius: var(--radius-pill);
    font-size: var(--text-xs);
    font-weight: 600;
    line-height: 1.25rem;
    background: color-mix(in srgb, var(--color-warning) 15%, transparent);
    color: var(--color-warning);
    width: fit-content;
  }

  .link-previews {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .content :global(code) {
    background: var(--color-surface-raised);
    padding: 0.125rem var(--space-1);
    border-radius: var(--radius-xs);
    font-family: var(--font-mono);
    font-size: 0.85em;
  }

  .content :global(pre) {
    background: var(--color-bg);
    border-radius: var(--radius-md);
    padding: var(--space-3);
    overflow-x: auto;
    border: 1px solid var(--color-surface-outline);
  }

  .content :global(pre code) {
    display: block;
    padding: 0;
    margin: 0;
    background: transparent;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }

  .content :global(.hljs) {
    color: var(--color-on-surface);
  }

  .content :global(.hljs-comment),
  .content :global(.hljs-quote) {
    color: var(--color-muted);
    font-style: italic;
  }

  .content :global(.hljs-keyword),
  .content :global(.hljs-selector-tag),
  .content :global(.hljs-subst) {
    color: color-mix(in srgb, var(--color-primary) 80%, var(--color-on-surface) 20%);
  }

  .content :global(.hljs-string),
  .content :global(.hljs-doctag),
  .content :global(.hljs-regexp) {
    color: color-mix(in srgb, var(--color-success) 75%, var(--color-on-surface) 25%);
  }

  .content :global(.hljs-title),
  .content :global(.hljs-section),
  .content :global(.hljs-function),
  .content :global(.hljs-name) {
    color: color-mix(in srgb, var(--color-primary) 78%, var(--color-on-surface) 22%);
  }

  .content :global(.hljs-number),
  .content :global(.hljs-literal),
  .content :global(.hljs-symbol),
  .content :global(.hljs-bullet) {
    color: color-mix(in srgb, var(--color-warning) 75%, var(--color-on-surface) 25%);
  }

  .content :global(.hljs-attr),
  .content :global(.hljs-attribute),
  .content :global(.hljs-variable),
  .content :global(.hljs-template-variable) {
    color: color-mix(in srgb, var(--color-error) 70%, var(--color-on-surface) 30%);
  }

  .content :global(.hljs-meta),
  .content :global(.hljs-meta .hljs-string) {
    color: color-mix(in srgb, var(--color-primary) 65%, var(--color-on-surface) 35%);
  }

  .content :global(img.file-image) {
    max-width: min(420px, 100%);
    border-radius: var(--radius-md);
    margin-top: var(--space-2);
    border: 1px solid var(--color-surface-outline);
  }

  .attachment-card {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    border: 1px solid var(--color-surface-outline);
    background: var(--color-surface-elevated);
    color: var(--color-on-surface);
    text-decoration: none;
    max-width: min(420px, 100%);
  }

  .attachment-card:hover {
    border-color: var(--color-outline-strong);
    background: var(--color-surface-raised);
    text-decoration: none;
  }

  .attachment-icon {
    display: inline-flex;
    color: var(--color-primary);
    flex-shrink: 0;
  }

  .attachment-details {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .attachment-name {
    font-weight: 500;
    font-size: var(--text-md);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .attachment-size {
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  .reactions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    margin-top: var(--space-1);
  }

  .reaction-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-pill);
    padding: 0.125rem var(--space-2);
    font-size: var(--text-sm);
    line-height: 1.25rem;
    border: 1px solid var(--color-surface-outline);
    background: var(--color-surface-elevated);
    color: var(--color-on-surface-variant);
  }

  .reaction-chip:hover {
    border-color: var(--color-outline-strong);
  }

  .reaction-chip .emoji {
    font-size: 1.1em;
  }

  .reaction-chip .custom-emoji {
    width: 1.2375rem;
    height: 1.2375rem;
    object-fit: contain;
    vertical-align: middle;
  }

  .reaction-chip.active {
    background: var(--color-primary-container);
    border-color: color-mix(in srgb, var(--color-primary) 45%, transparent);
    color: var(--color-on-surface);
  }

  .reaction-chip.add {
    color: var(--color-muted);
    font-weight: 600;
  }

  .thread-indicator {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0.125rem var(--space-2);
    border-radius: var(--radius-pill);
    border: 1px solid transparent;
    background: transparent;
    color: var(--color-primary);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }

  .thread-indicator:hover {
    background: var(--color-primary-container);
  }

  /* Floating per-message toolbar, shown on hover or keyboard focus. */
  .message-actions {
    position: absolute;
    top: calc(-1 * var(--space-3));
    right: var(--space-4);
    display: inline-flex;
    align-items: center;
    gap: 0;
    padding: var(--space-1);
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-surface-outline);
    background: var(--color-surface-elevated);
    box-shadow: var(--shadow-sm);
    opacity: 0;
    pointer-events: none;
    z-index: 2;
  }

  .message:hover .message-actions,
  .message:focus-within .message-actions {
    opacity: 1;
    pointer-events: auto;
  }

  .message-action {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 1.75rem;
    height: 1.75rem;
    padding: 0;
    border-radius: var(--radius-xs);
    border: none;
    background: transparent;
    color: var(--color-muted);
    cursor: pointer;
  }

  .message-action:hover,
  .message-action.active {
    background: var(--color-surface-raised);
    color: var(--color-on-surface);
  }

  .message-action.active {
    color: var(--color-primary);
  }

  .message-action.danger:hover {
    background: color-mix(in srgb, var(--color-error) 14%, transparent);
    color: var(--color-error);
  }
</style>
