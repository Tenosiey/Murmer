<!--
  Server selector and management screen. Users can add, edit and remove server
  entries, manage invite links and open the settings modal. The view also keeps
  server reachability indicators up to date.
-->
<script lang="ts">

  import { goto } from '$app/navigation';
  import { servers, selectedServer, type ServerEntry } from '#lib/stores/servers.ts';
  import { session } from '#lib/stores/session.ts';
  import { onMount, onDestroy } from 'svelte';
  import { get } from 'svelte/store';
  import SettingsModal from '#lib/components/SettingsModal.svelte';
  import { normalizeServerUrl } from '#lib/utils.ts';
  import { serverStatus } from '#lib/stores/serverStatus.ts';
  import { serverIdentityCache } from '#lib/stores/serverIdentity.ts';
  import { httpBaseFromWs } from '#lib/server-url.ts';
  import { connectionError } from '#lib/stores/connection.ts';
  import StatusDot from '#lib/components/StatusDot.svelte';
  import { createInviteLink, looksLikeInviteLink, parseInviteLink } from '#lib/invite.ts';
  import { pendingInvite } from '#lib/stores/pendingInvite.ts';
  import { isWebClient } from '#lib/platform.ts';
  import { pendingMessageLink } from '#lib/message-link.ts';
  import { t } from '#lib/i18n/index.ts';

  onMount(() => {
    if (!get(session).user) {
      goto('/login');
      return;
    }
    // A message link carries on to its server, but only to one the user
    // already added: following a link must never connect anywhere new.
    const link = get(pendingMessageLink);
    if (link) {
      const server = servers.get(link.server);
      if (server) {
        join(server);
        return;
      }
      pendingMessageLink.set(null);
      error = t('servers.unknownMessageLink');
    }
    serverStatus.start();
    // A web client is usually served by the Murmer server it belongs to
    // (WEB_CLIENT_DIR), so a first visit offers that server instead of an
    // empty field. Only a suggestion: nothing is saved until the user adds it.
    if (isWebClient && get(servers).length === 0 && !get(pendingInvite)) {
      newServer = location.origin;
    }
    // Surface the reason we were sent back here (wrong password, ban, ...).
    const carried = get(connectionError);
    if (carried) {
      error = carried;
      connectionError.set(null);
    }
  });

  onDestroy(() => {
    serverStatus.stop();
    clearCopyTimeout();
  });

  let newServer = $state('');
  let newName = $state('');
  let newPassword = $state('');
  /** URL of the saved entry the form is editing, or null when adding. */
  let editing: string | null = $state(null);
  let settingsOpen = $state(false);
  let error: string | null = $state(null);
  let copiedServer: string | null = $state(null);
  let copyTimeout: ReturnType<typeof setTimeout> | null = null;

  /**
   * An invite the user opened but has not accepted. Nothing is written to the
   * server list until they say yes: an invite carries a credential and arrives
   * from whoever sent the link, so adding it unasked would let a link change
   * a saved server's credentials behind the user's back.
   */
  const invite = $derived($pendingInvite);
  const inviteKnown = $derived(
    invite ? $servers.find((s) => s.url === invite.url) : undefined
  );

  function acceptInvite() {
    if (!invite) return;
    const entry: ServerEntry = {
      url: invite.url,
      name: invite.name || inviteKnown?.name || invite.url
    };
    const password = invite.password ?? inviteKnown?.password;
    if (password) entry.password = password;
    // The invite code is only worth keeping until the server has recorded us
    // as a member, but keeping it costs nothing and covers a first connect
    // that failed part-way through.
    const code = invite.code ?? inviteKnown?.invite;
    if (code) entry.invite = code;
    servers.upsert(entry);
    pendingInvite.set(null);
    join(entry);
  }

  function dismissInvite() {
    pendingInvite.set(null);
  }

  /**
   * A page served over HTTPS may not open a plaintext WebSocket or load
   * `http://` attachments, so a `ws://` server is unreachable from the hosted
   * web client no matter what the server itself allows. Say so instead of
   * letting the connection fail with a blocked-by-the-browser console error.
   */
  function mixedContentWarning(url: string): string | null {
    if (!isWebClient || typeof location === 'undefined') return null;
    if (location.protocol !== 'https:' || !url.startsWith('ws://')) return null;
    return t('servers.mixedContent', { url });
  }

  function clearCopyTimeout() {
    if (copyTimeout) {
      clearTimeout(copyTimeout);
      copyTimeout = null;
    }
  }

  function add() {
    error = null;
    const rawServer = newServer.trim();
    if (!rawServer) {
      error = t('servers.addressRequired');
      return;
    }

    const trimmedName = newName.trim();
    const trimmedPassword = newPassword.trim();
    let entry: ServerEntry;

    // An invite link is a full URL, so it has to be recognised before the
    // address path treats it as a hostname to normalize.
    const parsed = parseInviteLink(rawServer);
    if (!parsed && looksLikeInviteLink(rawServer)) {
      error = t('servers.inviteUnparseable');
      return;
    }
    if (parsed) {
      entry = {
        url: parsed.url,
        name: trimmedName || parsed.name || parsed.url
      };
      const password = trimmedPassword || parsed.password;
      if (password) {
        entry.password = password;
      }
      if (parsed.code) {
        entry.invite = parsed.code;
      }
    } else {
      entry = {
        url: normalizeServerUrl(rawServer),
        name: trimmedName || rawServer
      };
      if (trimmedPassword) {
        entry.password = trimmedPassword;
      }
    }

    if (editing) {
      const oldUrl = editing;
      if (entry.url !== oldUrl && servers.get(entry.url)) {
        error = t('servers.duplicateAddress', { url: entry.url });
        return;
      }
      // An invite code belongs to the server that issued it, so it survives
      // an edit only while the address stays the same.
      const code = servers.get(oldUrl)?.invite;
      if (!entry.invite && code && entry.url === oldUrl) entry.invite = code;
      servers.replace(oldUrl, entry);
      if (get(selectedServer) === oldUrl) selectedServer.set(entry.url);
    } else {
      servers.add(entry);
    }
    error = mixedContentWarning(entry.url);
    resetForm();
  }

  function resetForm() {
    editing = null;
    newServer = '';
    newName = '';
    newPassword = '';
  }

  function startEdit(server: ServerEntry) {
    error = null;
    editing = server.url;
    newServer = server.url;
    newName = server.name;
    newPassword = server.password ?? '';
    document.getElementById('create-title')?.scrollIntoView({ behavior: 'smooth' });
  }

  /** HTTP base for a stored server URL, for identity icon images. */
  function httpBase(url: string): string {
    try {
      return httpBaseFromWs(url);
    } catch {
      return '';
    }
  }

  function join(server: ServerEntry) {
    selectedServer.set(server.url);
    goto('/chat');
  }

  function removeServer(url: string) {
    if (editing === url) resetForm();
    servers.remove(url);
  }

  function logout() {
    session.set({ user: null });
    goto('/login');
  }

  function openSettings() {
    settingsOpen = true;
  }

  function closeSettings() {
    settingsOpen = false;
  }

  async function copyInvite(server: ServerEntry) {
    error = null;
    const link = createInviteLink(server, isWebClient ? location.origin : undefined);
    try {
      await navigator.clipboard.writeText(link);
      copiedServer = server.url;
      clearCopyTimeout();
      copyTimeout = setTimeout(() => {
        if (copiedServer === server.url) {
          copiedServer = null;
        }
        copyTimeout = null;
      }, 2000);
    } catch (err) {
      error = t('servers.copyFailed');
      if (import.meta.env.DEV) {
        console.error('Failed to copy invite link', err);
      }
    }
  }
</script>

<main class="servers-page page-container">
  <header class="page-header">
    <div class="title-group">
      <div class="eyebrow">{t('servers.eyebrow')}</div>
      <h1>{t('servers.title')}</h1>
      <p class="body-muted">{t('servers.intro')}</p>
    </div>
    <div class="account-card surface-card" aria-live="polite">
      <div class="avatar" aria-hidden="true">{($session.user ?? '??').slice(0, 2).toUpperCase()}</div>
      <div class="account-meta">
        <span class="label">{t('servers.signedInAs')}</span>
        <strong>{$session.user}</strong>
      </div>
      <div class="quick-actions">
        <button type="button" class="icon-btn" onclick={openSettings}>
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
          <span class="sr-only">{t('servers.openSettings')}</span>
        </button>
        <button type="button" class="icon-btn danger" onclick={logout}>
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
          <span class="sr-only">{t('servers.signOut')}</span>
        </button>
      </div>
    </div>
  </header>

  <SettingsModal open={settingsOpen} close={closeSettings} />

  {#if error}
    <div class="error-banner" role="alert">{error}</div>
  {/if}

  {#if invite}
    {const warning = $derived(mixedContentWarning(invite.url))}
    <section class="invite-banner surface-card" aria-labelledby="invite-title">
      <div class="invite-copy">
        <div class="eyebrow">{t('servers.invitedEyebrow')}</div>
        <h2 id="invite-title">{invite.name || invite.url}</h2>
        <p class="meta">{invite.url}</p>
        {#if inviteKnown}
          <p class="body-muted">{t('servers.inviteKnown', { name: inviteKnown.name })}</p>
        {/if}
        {#if invite.code}
          <p class="body-muted">{t('servers.inviteCode')}</p>
        {:else if invite.password}
          <p class="body-muted">{t('servers.invitePassword')}</p>
        {/if}
        {#if warning}
          <p class="invite-warning" role="alert">{warning}</p>
        {/if}
      </div>
      <div class="invite-actions">
        <button type="button" class="btn btn-primary" onclick={acceptInvite}>{t('servers.joinServer')}</button>
        <button type="button" class="btn btn-ghost" onclick={dismissInvite}>{t('servers.dismiss')}</button>
      </div>
    </section>
  {/if}

  <section class="create-card surface-card" aria-labelledby="create-title">
    <div class="card-copy">
      {#if editing}
        <h2 id="create-title">{t('servers.editTitle', { name: $servers.find((s) => s.url === editing)?.name ?? editing })}</h2>
        <p>{t('servers.editIntro')}</p>
      {:else}
        <h2 id="create-title">{t('servers.addTitle')}</h2>
        <p>{t('servers.addIntro')}</p>
      {/if}
    </div>
    <form class="add" onsubmit={(event) => { event.preventDefault(); add(); }}>
      <label class="field address-field">
        <span>{t('servers.address')}</span>
        <input bind:value={newServer} placeholder={t('servers.addressPlaceholder')} required />
      </label>
      <label class="field">
        <span>{t('servers.customName')}</span>
        <input bind:value={newName} placeholder={t('servers.customNamePlaceholder')} />
      </label>
      <label class="field">
        <span>{t('servers.password')}</span>
        <input type="password" bind:value={newPassword} placeholder={t('servers.passwordPlaceholder')} />
      </label>
      <div class="form-actions">
        <button type="submit" class="btn btn-primary">
          {editing ? t('servers.saveChanges') : t('servers.save')}
        </button>
        {#if editing}
          <button type="button" class="btn btn-ghost" onclick={resetForm}>{t('servers.cancelEdit')}</button>
        {/if}
      </div>
    </form>
  </section>

  <section class="server-list" aria-live="polite">
    <header class="section-header">
      <h2>{t('servers.savedTitle')}</h2>
      <span class="count">{t('servers.savedCount', { count: $servers.length })}</span>
    </header>
    {#if $servers.length === 0}
      <div class="empty-state surface-card">
        <h3>{t('servers.emptyTitle')}</h3>
        <p>{t('servers.emptyBody')}</p>
      </div>
    {:else}
      <div class="grid">
        {#each $servers as server}
          {const identity = $derived($serverIdentityCache[server.url])}
          <article class="server-card surface-card">
            <div class="status">
              <StatusDot online={$serverStatus[server.url]} />
              <span class="status-label">{$serverStatus[server.url] === null ? t('servers.checking') : $serverStatus[server.url] ? t('servers.online') : t('servers.offline')}</span>
            </div>
            <div class="card-title">
              {#if identity?.icon && httpBase(server.url)}
                <img
                  class="server-icon"
                  src={httpBase(server.url) + identity.icon}
                  alt=""
                  width="28"
                  height="28"
                  loading="lazy"
                />
              {/if}
              <h3>{identity?.name || server.name}</h3>
            </div>
            <p class="meta" title={server.url}>{server.url}</p>
            {#if identity?.description}
              <p class="description">{identity.description}</p>
            {/if}
            <div class="card-actions">
              <button type="button" class="btn btn-primary join" onclick={() => join(server)}>
                {t('servers.join')}
              </button>
              <button
                type="button"
                class="icon-btn"
                onclick={() => copyInvite(server)}
                title={copiedServer === server.url ? t('servers.copiedTooltip') : t('servers.copyInvite')}
              >
                {#if copiedServer === server.url}
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>
                {:else}
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                {/if}
                <span class="sr-only">{copiedServer === server.url ? t('servers.copied') : t('servers.copyInvite')}</span>
              </button>
              <button
                type="button"
                class="icon-btn"
                onclick={() => startEdit(server)}
                title={t('servers.edit', { name: server.name })}
              >
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
                <span class="sr-only">{t('servers.edit', { name: server.name })}</span>
              </button>
              <button type="button" class="icon-btn danger" onclick={() => removeServer(server.url)}>
                <svg
                  width="18"
                  height="18"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <path d="M10 11v6" />
                  <path d="M14 11v6" />
                  <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6" />
                  <path d="M3 6h18" />
                  <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
                </svg>
                <span class="sr-only">{t('servers.remove', { name: server.name })}</span>
              </button>
            </div>
          </article>
        {/each}
      </div>
    {/if}
  </section>
</main>


<style>
  .page-header {
    display: flex;
    gap: var(--space-5);
    align-items: flex-start;
    flex-wrap: wrap;
    justify-content: space-between;
  }

  .title-group {
    max-width: 32rem;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .title-group h1 {
    font-size: var(--text-2xl);
  }

  .title-group p {
    margin: 0;
  }

  .account-card {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    padding: var(--space-3) var(--space-4);
  }

  .avatar {
    width: var(--control-height-lg);
    height: var(--control-height-lg);
    border-radius: var(--radius-md);
    display: grid;
    place-items: center;
    font-weight: 600;
    font-size: var(--text-md);
    background: var(--color-primary-container);
    color: var(--color-primary);
    flex-shrink: 0;
  }

  .account-meta {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-right: var(--space-3);
  }

  .account-meta .label {
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  .account-meta strong {
    font-size: var(--text-md);
  }

  .quick-actions {
    display: flex;
    gap: var(--space-1);
  }

  .create-card {
    display: grid;
    grid-template-columns: minmax(220px, 1fr) 2fr;
    gap: var(--space-5);
    padding: var(--space-5);
  }

  .card-copy {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .card-copy h2 {
    font-size: var(--text-lg);
  }

  .card-copy p {
    margin: 0;
    color: var(--color-muted);
  }

  .add {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-4);
    align-items: end;
  }

  .add .address-field {
    grid-column: 1 / -1;
  }

  .form-actions {
    display: flex;
    gap: var(--space-2);
    justify-self: start;
  }

  .server-list {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .section-header {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--space-3);
  }

  .section-header h2 {
    font-size: var(--text-lg);
  }

  .count {
    font-size: var(--text-sm);
    color: var(--color-muted);
  }

  .empty-state {
    padding: var(--space-7) var(--space-5);
    text-align: center;
    display: grid;
    gap: var(--space-2);
  }

  .empty-state h3 {
    font-size: var(--text-lg);
  }

  .empty-state p {
    margin: 0;
    color: var(--color-muted);
  }

  .grid {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
  }

  .server-card {
    padding: var(--space-4);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .card-title {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .server-icon {
    width: 1.75rem;
    height: 1.75rem;
    border-radius: var(--radius-sm);
    object-fit: cover;
    flex-shrink: 0;
  }

  .server-card h3 {
    font-size: var(--text-lg);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .server-card .description {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-sm);
    line-height: 1.4;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .meta {
    margin: 0;
    color: var(--color-muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .status {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--color-muted);
    font-size: var(--text-sm);
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }

  .card-actions .join {
    flex: 1;
  }

  .invite-banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-5);
    border: 1px solid var(--color-primary);
  }

  .invite-copy {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .invite-copy h2 {
    margin: 0;
    font-size: var(--text-lg);
  }

  .invite-copy .meta {
    margin: 0;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--color-muted);
    overflow-wrap: anywhere;
  }

  .invite-copy p {
    margin: 0;
    font-size: var(--text-sm);
  }

  .invite-warning {
    color: var(--color-error);
  }

  .invite-actions {
    display: flex;
    gap: var(--space-2);
  }

  .error-banner {
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-md);
    font-size: var(--text-md);
    font-weight: 500;
    border: 1px solid color-mix(in srgb, var(--color-error) 35%, transparent);
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
    color: var(--color-error);
  }

  @media (max-width: 720px) {
    .create-card {
      grid-template-columns: 1fr;
    }

    .add {
      grid-template-columns: 1fr;
    }

    .account-card {
      width: 100%;
    }
  }
</style>
