<!--
  Chat page header: channel name/topic, own status menu, connection info,
  theme/notification toggles and the search/settings/leave/logout actions.
-->
<script lang="ts">
  import PingDot from '#lib/components/PingDot.svelte';
  import ConnectionBars from '#lib/components/ConnectionBars.svelte';
  import ConnectionStatsPanel from '#lib/components/ConnectionStatsPanel.svelte';
  import { ping } from '#lib/stores/ping.ts';
  import { session } from '#lib/stores/session.ts';
  import { displayNames } from '#lib/stores/profiles.ts';
  import { selectedServer } from '#lib/stores/servers.ts';
  import { serverIdentity } from '#lib/stores/serverIdentity.ts';
  import { httpBaseFromWs } from '#lib/server-url.ts';
  import { isUnencryptedRemote } from '#lib/utils.ts';
  import { theme } from '#lib/stores/theme.ts';
  import { statuses } from '#lib/stores/status.ts';
  import { STATUS_LABELS, USER_STATUS_VALUES } from '#lib/chat/constants.ts';
  import { channelNotifications, type ChannelNotificationPreference } from '#lib/stores/channelNotifications.ts';
  import { NOTIFICATION_OPTIONS } from '#lib/chat/constants.ts';
  import { ensureStatus } from '#lib/chat/helpers.ts';
  import type { UserStatus } from '#lib/types.ts';
  import { t } from '#lib/i18n/index.ts';

  interface Props {
    channelId: number;
    channelName: string;
    topic: string;
    /** The channel is end-to-end encrypted; the server stores ciphertext only. */
    encrypted?: boolean;
    serverStrength: number;
    statusMap: Record<string, UserStatus>;
    onEditTopic: () => void;
    onOpenSearch: () => void;
    onOpenReminders: () => void;
    onOpenMentions: () => void;
    onOpenSaved: () => void;
    /** Mentions from other channels since the inbox was last opened. */
    mentionsUnseen?: number;
    /** Reminders that have fired plus scheduled messages the server refused. */
    reminderAttention?: number;
    onOpenSettings: () => void;
    wikiOpen?: boolean;
    onToggleWiki?: () => void;
    showServerDashboard?: boolean;
    onOpenServerDashboard?: () => void;
    onLeaveServer: () => void;
    onLogout: () => void;
    /** Open the signed-in user's own profile (where it can be edited). */
    onOpenProfile: () => void;
  }

  let {
    channelId,
    channelName,
    topic,
    encrypted = false,
    serverStrength,
    statusMap,
    onEditTopic,
    onOpenSearch,
    onOpenReminders,
    onOpenMentions,
    onOpenSaved,
    mentionsUnseen = 0,
    reminderAttention = 0,
    onOpenSettings,
    wikiOpen = false,
    onToggleWiki = () => {},
    showServerDashboard = false,
    onOpenServerDashboard = () => {},
    onLeaveServer,
    onLogout,
    onOpenProfile
  }: Props = $props();

  let httpBase = $derived($selectedServer ? httpBaseFromWs($selectedServer) : '');

  const statusOptions: Array<{ value: UserStatus; label: string }> =
    USER_STATUS_VALUES.map((value) => ({
      value,
      label: STATUS_LABELS[value]
    }));

  /** The header menu that is open; at most one at a time. */
  let openMenu: 'status' | 'notifications' | 'stats' | null = $state(null);

  let currentUserStatus = $derived($session.user
    ? ensureStatus(statusMap, $session.user, 'online')
    : 'offline');
  let currentUserStatusLabel = $derived(STATUS_LABELS[currentUserStatus]);

  let currentNotificationPreference = $derived(($channelNotifications[channelId] ?? 'all') as ChannelNotificationPreference);
  let notificationMenuLabel = $derived((() => {
    const found = NOTIFICATION_OPTIONS.find((option) => option.value === currentNotificationPreference);
    return found ? found.label : t('chatHeader.allMessages');
  })());

  // Close any open menu when the user switches channels.
  $effect(() => {
    void channelId;
    openMenu = null;
  });

  // The toggles and the menus stop their clicks from propagating, so any click
  // that reaches the window landed outside every menu.
  function toggleMenu(menu: NonNullable<typeof openMenu>, event: MouseEvent) {
    event.stopPropagation();
    openMenu = openMenu === menu ? null : menu;
  }

  function selectStatus(value: UserStatus) {
    statuses.setSelf(value, true);
    openMenu = null;
  }

  function selectNotificationPreference(value: ChannelNotificationPreference) {
    channelNotifications.setPreference(channelId, value);
    openMenu = null;
  }

  function handleMenuKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      openMenu = null;
      event.stopPropagation();
      event.preventDefault();
    }
  }
</script>

<!-- Focus stays on the toggle, so Escape is heard on the window, not the menu. -->
<svelte:window onclick={() => (openMenu = null)} onkeydown={(event) => openMenu && handleMenuKeydown(event)} />

<div class="header">
  <div class="title">
    {#if $serverIdentity && ($serverIdentity.name || $serverIdentity.icon)}
      <div class="server-identity" title={$serverIdentity.description || $serverIdentity.name}>
        {#if $serverIdentity.icon}
          <img src={httpBase + $serverIdentity.icon} alt="" width="20" height="20" />
        {/if}
        {#if $serverIdentity.name}
          <span class="server-name">{$serverIdentity.name}</span>
        {/if}
      </div>
    {/if}
    {#if $selectedServer && isUnencryptedRemote($selectedServer)}
      <span class="unencrypted-badge" title={t('chatHeader.notEncryptedHint')}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/></svg>
        {t('chatHeader.notEncrypted')}
      </span>
    {/if}
    <h1>
      {channelName}
      {#if encrypted}
        <span
          class="encrypted-badge"
          title={t('chatHeader.endToEndEncrypted2')}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
          <span class="sr-only">{t('chatHeader.endToEndEncrypted')}</span>
        </span>
      {/if}
    </h1>
    {#if topic}
      <p class="topic" title={topic}>{topic}</p>
    {:else}
      <p class="topic empty">{t('chatHeader.noTopicSet')}</p>
    {/if}
  </div>
  <div class="actions">
    <div class="action-group">
      <button
        class="user"
        onclick={onOpenProfile}
        title={t('chatHeader.yourProfile')}
      >{$session.user ? $displayNames($session.user) : ''}</button>
      <div class="status-control">
      <button
        class="btn btn-ghost status-button"
        aria-haspopup="true"
        aria-expanded={openMenu === 'status'}
        onclick={(event) => toggleMenu('status', event)}
        title={t('chatHeader.setStatus', { status: currentUserStatusLabel })}
      >
        <span class={`status ${currentUserStatus}`}></span>
        <span class="status-button-label">{currentUserStatusLabel}</span>
        <svg
          width="12"
          height="12"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <polyline points="6 9 12 15 18 9"></polyline>
        </svg>
      </button>
      {#if openMenu === 'status'}
        <div
          class="status-menu"
          role="menu"
          tabindex="-1"
          onclick={(event) => event.stopPropagation()}
          onkeydown={handleMenuKeydown}
        >
          {#each statusOptions as option}
            <button
              class={{ active: option.value === currentUserStatus }}
              onclick={() => selectStatus(option.value)}
              role="menuitemradio"
              aria-checked={option.value === currentUserStatus}
            >
              <span class={`status ${option.value}`}></span>
              <span class="status-option-label">{option.label}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
      <div class="connection-control">
        <button
          class="connection-info"
          aria-haspopup="true"
          aria-expanded={openMenu === 'stats'}
          onclick={(event) => toggleMenu('stats', event)}
          title={t('chatHeader.connectionStats')}
        >
          <PingDot ping={$ping} />
          <ConnectionBars strength={serverStrength} />
        </button>
        {#if openMenu === 'stats'}
          <div
            class="stats-menu"
            role="menu"
            tabindex="-1"
            onclick={(event) => event.stopPropagation()}
            onkeydown={handleMenuKeydown}
          >
            <ConnectionStatsPanel />
          </div>
        {/if}
      </div>
    </div>
    <div class="action-group">
    <button
      class="icon-btn"
      onclick={() => theme.toggle()}
      title={t($theme === 'dark' ? 'chatHeader.lightTheme' : 'chatHeader.darkTheme')}
      aria-pressed={$theme === 'light'}
    >
      {#if $theme === 'dark'}
        <svg
          width="20"
          height="20"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <circle cx="12" cy="12" r="4" />
          <path d="M12 2v2" />
          <path d="M12 20v2" />
          <path d="m4.93 4.93 1.41 1.41" />
          <path d="m17.66 17.66 1.41 1.41" />
          <path d="M2 12h2" />
          <path d="M20 12h2" />
          <path d="m6.34 17.66-1.41 1.41" />
          <path d="m19.07 4.93-1.41 1.41" />
        </svg>
        <span class="sr-only">{t('chatHeader.switchToLightTheme')}</span>
      {:else}
        <svg
          width="20"
          height="20"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401" />
        </svg>
        <span class="sr-only">{t('chatHeader.switchToDarkTheme')}</span>
      {/if}
    </button>
    <button class="icon-btn" onclick={onEditTopic} title={t('chatHeader.editChannelTopic')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path
          d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"
        />
        <path d="m15 5 4 4" />
      </svg>
      <span class="sr-only">{t('chatHeader.editChannelTopic')}</span>
    </button>
    <div class="notification-control">
      <button
        class="icon-btn"
        aria-haspopup="true"
        aria-expanded={openMenu === 'notifications'}
        onclick={(event) => toggleMenu('notifications', event)}
        title={t('chatHeader.notifications', { preference: notificationMenuLabel })}
      >
        <span class="notification-icon" aria-hidden="true">
          {#if currentNotificationPreference === 'mute'}
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8.7 3A6 6 0 0 1 18 8c0 4.5 1.8 5.3 2 6"/><path d="M17 17H4c-.3 0-.6-.1-.7-.4-.2-.2-.3-.5-.2-.8.5-1 1.9-2.7 1.9-7.8"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/><line x1="2" y1="2" x2="22" y2="22"/></svg>
          {:else if currentNotificationPreference === 'mentions'}
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/></svg>
          {:else}
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/></svg>
          {/if}
        </span>
        <span class="sr-only">{t('chatHeader.configureChannelNotifications')}</span>
      </button>
      {#if openMenu === 'notifications'}
        <div
          class="notification-menu"
          role="menu"
          tabindex="-1"
          onclick={(event) => event.stopPropagation()}
          onkeydown={handleMenuKeydown}
        >
          {#each NOTIFICATION_OPTIONS as option}
            <button
              class={{ active: option.value === currentNotificationPreference }}
              onclick={() => selectNotificationPreference(option.value)}
              role="menuitemradio"
              aria-checked={option.value === currentNotificationPreference}
            >
              <span class="notification-option-icon" aria-hidden="true">{option.icon}</span>
              <span class="notification-option-text">
                <span class="label">{option.label}</span>
                <span class="description">{option.description}</span>
              </span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
    </div>
    <div class="action-group">
    <button
      class="icon-btn"
      onclick={onToggleWiki}
      title={t(wikiOpen ? 'chatHeader.closeWiki' : 'chatHeader.openWiki')}
      aria-pressed={wikiOpen}
    >
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M12 7v14" />
        <path
          d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"
        />
      </svg>
      <span class="sr-only">{t('chatHeader.toggleChannelWiki')}</span>
    </button>
    <button class="icon-btn attention-btn" onclick={onOpenMentions} title={t('chatHeader.mentions')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <circle cx="12" cy="12" r="4" />
        <path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8" />
      </svg>
      {#if mentionsUnseen > 0}
        <span class="attention mention" aria-hidden="true"></span>
      {/if}
      <span class="sr-only">
        {mentionsUnseen > 0
          ? t('chatHeader.mentionsNew', { count: mentionsUnseen })
          : t('chatHeader.mentionsLabel')}
      </span>
    </button>
    <button class="icon-btn" onclick={onOpenSaved} title={t('chatHeader.savedMessages')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z" />
      </svg>
      <span class="sr-only">{t('chatHeader.savedMessages')}</span>
    </button>
    <button
      class="icon-btn attention-btn"
      onclick={onOpenReminders}
      title={t('chatHeader.remindersAndScheduledMessages')}
    >
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <circle cx="12" cy="13" r="8" />
        <path d="M12 9v4l2.5 2" />
        <path d="M5 3 2.5 5.5" />
        <path d="m19 3 2.5 2.5" />
      </svg>
      {#if reminderAttention > 0}
        <span class="attention" aria-hidden="true"></span>
      {/if}
      <span class="sr-only">
        {reminderAttention > 0
          ? t('chatHeader.remindersAttention', { count: reminderAttention })
          : t('chatHeader.remindersLabel')}
      </span>
    </button>
    <button class="icon-btn" onclick={onOpenSearch} title={t('chatHeader.searchMessages')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <circle cx="11" cy="11" r="7" />
        <line x1="20" y1="20" x2="16.65" y2="16.65" />
      </svg>
      <span class="sr-only">{t('chatHeader.searchMessages')}</span>
    </button>
    {#if showServerDashboard}
      <button class="icon-btn" onclick={onOpenServerDashboard} title={t('chatHeader.serverDashboard')}>
        <svg
          width="20"
          height="20"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10" />
          <path d="M9.5 12l1.8 1.8 3.2-3.6" />
        </svg>
        <span class="sr-only">{t('chatHeader.openServerDashboard')}</span>
      </button>
    {/if}
    <button class="icon-btn" onclick={onOpenSettings} title={t('chatHeader.settings')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path
          d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"
        />
        <circle cx="12" cy="12" r="3" />
      </svg>
      <span class="sr-only">{t('chatHeader.openSettings')}</span>
    </button>
    <button class="icon-btn" onclick={onLeaveServer} title={t('chatHeader.leaveServer2')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="m16 17 5-5-5-5" />
        <path d="M21 12H9" />
        <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
      </svg>
      <span class="sr-only">{t('chatHeader.leaveServer')}</span>
    </button>
    </div>
    <div class="action-group">
    <button class="icon-btn danger" onclick={onLogout} title={t('chatHeader.logout')}>
      <svg
        width="20"
        height="20"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M12 2v10" />
        <path d="M18.4 6.6a9 9 0 1 1-12.77.04" />
      </svg>
      <span class="sr-only">{t('chatHeader.signOut')}</span>
    </button>
    </div>
  </div>
</div>

<style>
  /* A count would not fit in an icon button, and the number is not the point:
     the dot says "something in there is waiting for you". */
  .attention-btn {
    position: relative;
  }

  .attention-btn .attention {
    position: absolute;
    top: var(--space-1);
    right: var(--space-1);
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: var(--color-primary);
    border: 2px solid var(--color-surface);
  }

  /* The same red as a channel's mention badge: somebody wants you. */
  .attention-btn .attention.mention {
    background: var(--color-error);
  }

  /* Compact toolbar: channel identity left, grouped actions right. */
  .header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-4);
    min-height: 3.5rem;
    padding: var(--space-2) var(--space-4);
    background: var(--color-surface);
    border-bottom: 1px solid var(--color-surface-outline);
    flex-wrap: wrap;
  }

  .title {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
    min-width: 0;
  }

  .title h1 {
    font-size: var(--text-lg);
    font-weight: 600;
    white-space: nowrap;
  }

  .server-identity {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: var(--space-2);
    min-width: 0;
    padding-right: var(--space-3);
    border-right: 1px solid var(--color-surface-outline);
  }

  .server-identity img {
    width: 1.25rem;
    height: 1.25rem;
    border-radius: var(--radius-sm);
    object-fit: cover;
    flex-shrink: 0;
  }

  .server-name {
    font-size: var(--text-md);
    font-weight: 600;
    color: var(--color-on-surface);
    max-width: 12rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .title h1::before {
    content: '#';
    margin-right: var(--space-1);
    color: var(--color-muted);
    font-weight: 500;
  }

  .unencrypted-badge {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: var(--space-1);
    white-space: nowrap;
    font-size: var(--text-sm);
    color: var(--color-warning);
    cursor: help;
  }

  .encrypted-badge {
    display: inline-flex;
    align-items: center;
    color: var(--color-muted);
    vertical-align: baseline;
  }

  .topic {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--color-muted);
    max-width: min(32rem, 40vw);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    border-left: 1px solid var(--color-surface-outline);
    padding-left: var(--space-3);
  }

  .topic.empty {
    font-style: italic;
    opacity: 0.8;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    flex-wrap: wrap;
  }

  .action-group {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    position: relative;
  }

  .action-group + .action-group {
    margin-left: var(--space-2);
    padding-left: var(--space-2);
    border-left: 1px solid var(--color-surface-outline);
  }

  /* Own name: a button that opens the profile editor, styled as plain text. */
  .user {
    display: inline-flex;
    align-items: center;
    padding: 0 var(--space-2);
    color: var(--color-on-surface-variant);
    font-weight: 600;
    font-size: var(--text-sm);
    background: none;
    border: none;
    font-family: inherit;
    cursor: pointer;
  }

  .user:hover {
    color: var(--color-on-surface);
  }

  .status-control {
    position: relative;
  }

  .status-button {
    min-height: var(--control-height);
    padding: 0 var(--space-3);
    font-size: var(--text-sm);
    white-space: nowrap;
  }

  .status-button-label {
    text-transform: capitalize;
  }

  .status-menu {
    position: absolute;
    top: calc(100% + var(--space-1));
    right: 0;
    min-width: 11rem;
    background: var(--color-surface-elevated);
    border: 1px solid var(--color-surface-outline);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    padding: var(--space-1);
    display: flex;
    flex-direction: column;
    z-index: var(--z-dropdown);
  }

  .status-menu button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    border: none;
    background: transparent;
    color: inherit;
    border-radius: var(--radius-xs);
    padding: var(--space-2) var(--space-3);
    text-align: left;
    font-size: var(--text-md);
    cursor: pointer;
  }

  .status-menu button:hover,
  .status-menu button:focus-visible,
  .status-menu button.active {
    background: var(--color-surface-raised);
    outline: none;
  }

  .status-menu .status {
    width: 0.5rem;
    height: 0.5rem;
  }

  .status-menu button.active {
    font-weight: 600;
  }

  .status-option-label {
    flex: 1;
    text-transform: capitalize;
  }

  .connection-control {
    position: relative;
  }

  .connection-info {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2);
    border: none;
    background: transparent;
    border-radius: var(--radius-xs);
    cursor: pointer;
  }

  .connection-info:hover,
  .connection-info:focus-visible {
    background: var(--color-surface-raised);
    outline: none;
  }

  .stats-menu {
    position: absolute;
    top: calc(100% + var(--space-1));
    right: 0;
    background: var(--color-surface-elevated);
    border: 1px solid var(--color-surface-outline);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    z-index: var(--z-dropdown);
  }

  .notification-control {
    position: relative;
  }

  .notification-icon {
    display: inline-flex;
    line-height: 1;
  }

  .notification-menu {
    position: absolute;
    top: calc(100% + var(--space-1));
    right: 0;
    min-width: 16rem;
    padding: var(--space-1);
    border-radius: var(--radius-md);
    border: 1px solid var(--color-surface-outline);
    background: var(--color-surface-elevated);
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    z-index: var(--z-dropdown);
  }

  .notification-menu button {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-xs);
    border: none;
    background: transparent;
    color: var(--color-on-surface);
    cursor: pointer;
    text-align: left;
  }

  .notification-menu button:hover,
  .notification-menu button.active {
    background: var(--color-surface-raised);
  }

  .notification-option-icon {
    font-size: var(--text-md);
  }

  .notification-option-text {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
  }

  .notification-option-text .label {
    font-weight: 500;
    font-size: var(--text-md);
  }

  .notification-option-text .description {
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  .status {
    width: 0.625rem;
    height: 0.625rem;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .status.online {
    background: var(--color-success);
  }

  .status.away {
    background: var(--color-warning);
  }

  .status.busy {
    background: var(--color-error);
  }

  .status.offline {
    background: var(--color-outline-strong);
  }

  @media (max-width: 768px) {
    .header {
      flex-direction: column;
      align-items: stretch;
    }

    .actions {
      justify-content: flex-start;
    }

    .topic {
      max-width: 100%;
    }
  }
</style>
