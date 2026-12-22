<!--
  Primary chat surface: the connection lifecycle, which channel is open,
  the voice session, the composer and the message list with its scroll
  behaviour. The sections around it live in `#lib/components/chat/` and
  report back through callbacks; logic worth testing lives in
  `#lib/chat/`. The scroll handling stays here on purpose: it reacts to
  history pages, channel switches and jumps to a message, all of which this
  page drives (see agents/skills/svelte-ui.md before moving it).
-->
<script lang="ts">
  import { onMount, onDestroy, tick } from 'svelte';
  import { chat } from '#lib/stores/chat.ts';
  import { userRoleIds } from '#lib/stores/roles.ts';
  import { roleDefinitions } from '#lib/stores/roleDefinitions.ts';
  import { channelOverrides } from '#lib/stores/channelOverrides.ts';
  import { canSpeak, resetVoicePermissions } from '#lib/stores/voicePermissions.ts';
  import { can, myPermissions } from '#lib/stores/permissions.ts';
  import { PERMISSIONS } from '#lib/chat/permissions.ts';
  import { session } from '#lib/stores/session.ts';
  import { uploadAttachment } from '#lib/upload.ts';
  import { sealedUploadKeys } from '#lib/message-utils.ts';
  import { displayNames, profiles } from '#lib/stores/profiles.ts';
  import { voice, voiceVideo } from '#lib/stores/voice.ts';
  import { selectedServer, servers } from '#lib/stores/servers.ts';
  import { onlineUsers } from '#lib/stores/online.ts';
  import { offlineUsers } from '#lib/stores/users.ts';
  import { outputMuted, microphoneMuted, alwaysViaServer } from '#lib/stores/settings.ts';
  import { serverRelay } from '#lib/stores/iceConfig.ts';
  import { remoteAudio } from '#lib/voice/remoteAudio.ts';
  import { get } from 'svelte/store';
  import { goto } from '$app/navigation';
  import SettingsModal from '#lib/components/SettingsModal.svelte';
  import SearchOverlay from '#lib/components/SearchOverlay.svelte';
  import HelpOverlay from '#lib/components/HelpOverlay.svelte';
  import VolumeMenu from '#lib/components/VolumeMenu.svelte';
  import ChannelSidebar from '#lib/components/chat/ChannelSidebar.svelte';
  import ChatHeader from '#lib/components/chat/ChatHeader.svelte';
  import PinnedBar from '#lib/components/chat/PinnedBar.svelte';
  import UserList from '#lib/components/chat/UserList.svelte';
  import MessageItem from '#lib/components/chat/MessageItem.svelte';
  import MessageComposer from '#lib/components/chat/MessageComposer.svelte';
  import ConversationPanel from '#lib/components/chat/ConversationPanel.svelte';
  import ConnectionOverlay from '#lib/components/chat/ConnectionOverlay.svelte';
  import SidebarResizer from '#lib/components/chat/SidebarResizer.svelte';
  import DmPanel from '#lib/components/chat/DmPanel.svelte';
  import UserMenu from '#lib/components/chat/UserMenu.svelte';
  import ChannelMenu from '#lib/components/chat/ChannelMenu.svelte';
  import MentionsInbox from '#lib/components/chat/MentionsInbox.svelte';
  import SavedMessages from '#lib/components/chat/SavedMessages.svelte';
  import { savedEntry, savedMessages, toggleSavedMessage } from '#lib/stores/savedMessages.ts';
  import { mentionInbox } from '#lib/stores/mentionInbox.ts';
  import { ping } from '#lib/stores/ping.ts';
  import { channels } from '#lib/stores/channels.ts';
  import { voiceChannels } from '#lib/stores/voiceChannels.ts';
  import type { ChannelInfo, ForwardInfo } from '#lib/types.ts';
  import { forwardOptions, forwardedDmText, parseForwardTarget } from '#lib/chat/forward.ts';
  import {
    parseWhen,
    scheduleBoundsError,
    reminderTextError,
    describeWhen
  } from '#lib/chat/schedule.ts';
  import { leftSidebarWidth, rightSidebarWidth } from '#lib/stores/layout.ts';
  import { channelTopics } from '#lib/stores/channelTopics.ts';
  import { statuses } from '#lib/stores/status.ts';
  import { startAutoAway } from '#lib/stores/autoAway.ts';
  import {
    createMessageLink,
    parseMessageLink,
    pendingMessageLink,
    type MessageLink
  } from '#lib/message-link.ts';
  import { isWebClient } from '#lib/platform.ts';
  import { APP_VERSION } from '#lib/version.ts';
  import { parseSlashCommand } from '#lib/chat/commands.ts';
  import { parseSearchQuery } from '#lib/chat/search.ts';
  // Side effect only: starts reading `/tts` messages aloud.
  import '#lib/tts.ts';
  import { pinned } from '#lib/stores/pins.ts';
  import { scheduledAttention } from '#lib/stores/scheduled.ts';
  import { typing } from '#lib/stores/typing.ts';
  import { unread } from '#lib/stores/unread.ts';
  import { threadData } from '#lib/stores/thread.ts';
  import { dm } from '#lib/stores/dm.ts';
  import { channelDraft, drafts, threadDraft } from '#lib/stores/drafts.ts';
  import { channelKeys } from '#lib/stores/channelKeys.ts';
  import {
    watchedScreenShares,
    screenShareTiles,
    openScreenShare,
    closeScreenShare,
    closeAllScreenShares,
    leaveScreenShareAsViewer,
    stopScreenShare,
    toggleScreenSharePreview
  } from '#lib/stores/screenShare.ts';
  import ScreenShareLayer from '#lib/components/ScreenShareLayer.svelte';
  import {
    activeWebcams,
    localCameraStream,
    stopCamera
  } from '#lib/stores/webcam.ts';
  import WebcamStage from '#lib/components/WebcamStage.svelte';
  import { loadKeyPair, seedOf, sign } from '#lib/keypair.ts';
  import { pqKeysFromSeed, pqSign } from '#lib/pq-keys.ts';
  import { httpBaseFromWs } from '#lib/server-url.ts';
  import { connection, connectionError } from '#lib/stores/connection.ts';
  import { reconnectDelay } from '#lib/websocket-manager.ts';
  import { uploadConfig, describeUploadRejection } from '#lib/stores/uploadConfig.ts';
  import { slowModeWait } from '#lib/stores/chatSettings.ts';
  import { describeServerError, isFatalConnectionError } from '#lib/errors.ts';
  import { NOTICES, describeForceDisconnect } from '#lib/chat/notices.ts';
  import type { Message, WebcamTile } from '#lib/types.ts';
  import {
    pingToStrength,
    buildMessageBlocks,
    describeDuration,
    mergeStatuses,
    latestMessageId,
    describeTyping,
    countThreadReplies,
    mergeThreadMessages,
    canEditMessage,
    lastEditableMessage,
    canDeleteMessage
  } from '#lib/chat/helpers.ts';
  import { dialogs } from '#lib/stores/dialogs.ts';
  import {
    hotkeys,
    eventToCombo,
    firesWhileTyping,
    isTextInputTarget,
    type HotkeyActionId
  } from '#lib/stores/hotkeys.ts';
  import {
    setGlobalHotkeyActions,
    clearGlobalHotkeyActions
  } from '#lib/stores/globalHotkeys.ts';
  import EmojiPicker from '#lib/components/EmojiPicker.svelte';
  import {
    MAX_TOPIC_LENGTH,
    STATUS_LABELS,
    DEFAULT_CHANNEL_NAME,
    MAX_REMINDER_TEXT_LENGTH,
    MAX_REPORT_REASON_LENGTH
  } from '#lib/chat/constants.ts';
  import ServerDashboardModal from '#lib/components/ServerDashboardModal.svelte';
  import SchedulePanel from '#lib/components/SchedulePanel.svelte';
  import UserProfileModal from '#lib/components/UserProfileModal.svelte';
  import WikiView from '#lib/components/wiki/WikiView.svelte';
  import { wikilinks } from '#lib/wiki/links.ts';
  import { fileDrop } from '#lib/chat/fileDrop.ts';
  import { groupMentionsIn } from '#lib/chat/mentions.ts';
  import { t } from '#lib/i18n/index.ts';
  import CallBanner from '#lib/components/CallBanner.svelte';
  import { setCallVoiceHooks } from '#lib/stores/calls.ts';

  let message = $state('');
  let composer: MessageComposer | undefined = $state();
  let previewUrl: string | null = $state(null);
  let pendingFile: File | null = $state(null);
  let pendingSpoiler = $state(false);
  let dragActive = $state(false);

  let highlightedMessageId: number | null = $state(null);
  let pendingScrollToMessage: number | null = null;
  let highlightTimer: ReturnType<typeof setTimeout> | null = null;

  let commandFeedback: string | null = $state(null);
  let commandFeedbackType: 'info' | 'error' = $state('info');
  let feedbackTimer: ReturnType<typeof setTimeout> | null = null;

  let searchOpen = $state(false);
  let searchOverlay: SearchOverlay | undefined = $state();

  let wikiOpen = $state(false);
  let wikiView: WikiView | undefined = $state();
  /** Page a wikilink asked to open; consumed by WikiView on mount. */
  let wikiInitialSlug: string | null = $state(null);

  let helpOpen = $state(false);
  let helpOverlay: HelpOverlay | undefined = $state();

  let remindersOpen = $state(false);
  let mentionsOpen = $state(false);
  let savedOpen = $state(false);

  let now = $state(Date.now());
  let expiryTicker: number | null = null;

  let replyingTo: Message | null = $state(null);
  let threadRootId: number | null = $state(null);
  const dmConversations = dm.conversations;
  /* Last-read message id captured when entering the channel; the "New"
     divider stays anchored there until the user switches channels. */
  let unreadMarkerAfterId = $state(0);

  function setCommandFeedback(message: string, type: 'info' | 'error' = 'info') {
    commandFeedback = message;
    commandFeedbackType = type;
    if (feedbackTimer) {
      clearTimeout(feedbackTimer);
    }
    feedbackTimer = setTimeout(() => {
      commandFeedback = null;
      feedbackTimer = null;
    }, 4000);
  }

  function clearCommandFeedback() {
    if (feedbackTimer) {
      clearTimeout(feedbackTimer);
      feedbackTimer = null;
    }
    commandFeedback = null;
    commandFeedbackType = 'info';
  }

  function openHelp() {
    clearCommandFeedback();
    helpOpen = true;
    helpOverlay?.focusPanel();
  }

  function closeHelp() {
    helpOpen = false;
  }

  function openReminders() {
    clearCommandFeedback();
    remindersOpen = true;
  }

  function closeReminders() {
    remindersOpen = false;
  }

  function openMentions() {
    clearCommandFeedback();
    mentionsOpen = true;
  }

  function closeMentions() {
    mentionsOpen = false;
  }

  function openSaved() {
    clearCommandFeedback();
    savedOpen = true;
  }

  function closeSaved() {
    savedOpen = false;
  }

  /**
   * Ask for a "when" and a note, then set a reminder anchored to a message.
   *
   * The note is never pre-filled from the message: in an encrypted channel the
   * server would then be holding a plaintext copy of something it is not
   * supposed to be able to read, and a rule that only sometimes applies is a
   * rule somebody eventually forgets. What the user types is what is stored.
   */
  async function remindAboutMessage(msg: Message) {
    const messageId = typeof msg.id === 'number' ? msg.id : undefined;
    const when = await dialogs.prompt({
      title: t('chatPage.remindTitle'),
      label: t('chatPage.when'),
      placeholder: t('chatPage.whenPlaceholder'),
      initial: '1h'
    });
    if (when === null) return;
    const preview = parseWhen(when);
    if (!preview) {
      void dialogs.alert({
        title: t('chatPage.remindTitle'),
        message: t('chatPage.notATime', { input: when })
      });
      return;
    }
    const previewBounds = scheduleBoundsError(preview);
    if (previewBounds) {
      void dialogs.alert({ title: t('chatPage.remindTitle'), message: previewBounds });
      return;
    }
    const note = await dialogs.prompt({
      title: t('chatPage.reminderAt', { when: describeWhen(preview.toISOString()) }),
      label: t('chatPage.note'),
      maxLength: MAX_REMINDER_TEXT_LENGTH,
      placeholder: t('chatPage.notePlaceholder')
    });
    if (note === null) return;
    const invalid = reminderTextError(note);
    if (invalid) {
      void dialogs.alert({ title: t('chatPage.remindTitle'), message: invalid });
      return;
    }
    // Re-read the "when" now rather than reusing what it meant two dialogs
    // ago. A "45s" typed while the note prompt was still open would otherwise
    // be sent as a time already in the past, and the server would answer with
    // a message about bounds rather than about anything the user did. Both
    // readings are what was meant: a duration counts from finishing, an
    // absolute time is the same instant either way.
    const at = parseWhen(when);
    const bounds = at ? scheduleBoundsError(at) : t('chatPage.notATimeShort');
    if (!at || bounds) {
      void dialogs.alert({ title: t('chatPage.remindTitle'), message: bounds ?? '' });
      return;
    }
    chat.setReminder(note.trim(), at.toISOString(), messageId);
    setCommandFeedback(t('chatPage.reminderSet', { when: describeWhen(at.toISOString()) }));
  }

  /** Jump to a message in any channel — a reminder's or a mention's. */
  function openMessageIn(channelId: number, messageId: number) {
    if (!$channels.some((channel) => channel.id === channelId)) return;
    joinChannel(channelId);
    focusMessage(messageId);
  }

  function setPendingFile(file: File | null) {
    // The server enforces its upload policy on /upload; checking here as well
    // saves a doomed round trip and names the actual reason. Covers the picker,
    // drag & drop and paste alike.
    if (file) {
      const rejection = describeUploadRejection(file);
      if (rejection) {
        setCommandFeedback(rejection, 'error');
        return;
      }
    }
    if (previewUrl) {
      URL.revokeObjectURL(previewUrl);
      previewUrl = null;
    }
    pendingFile = file;
    pendingSpoiler = false;
    if (pendingFile && pendingFile.type.startsWith('image/')) {
      previewUrl = URL.createObjectURL(pendingFile);
    }
  }

  function clearPendingFile() {
    setPendingFile(null);
  }

  function toggleReaction(messageId: number | undefined, emoji: string, users: string[]) {
    if (typeof messageId !== 'number') return;
    const current = $session.user;
    if (!current) return;
    const hasReaction = users.includes(current);
    chat.react(messageId, emoji, hasReaction ? 'remove' : 'add');
  }

  let emojiPickerOpen = $state(false);
  let emojiPickerX = $state(0);
  let emojiPickerY = $state(0);
  let emojiPickerMessageId: number | null = null;

  function openEmojiPicker(messageId: number | undefined, event: MouseEvent) {
    if (typeof messageId !== 'number') return;
    emojiPickerMessageId = messageId;
    emojiPickerX = event.clientX;
    emojiPickerY = event.clientY;
    emojiPickerOpen = true;
  }

  function closeEmojiPicker() {
    emojiPickerOpen = false;
    emojiPickerMessageId = null;
  }

  function pickReaction(emoji: string) {
    if (emojiPickerMessageId === null) return;
    chat.react(emojiPickerMessageId, emoji, 'add');
  }

  let inVoice = $state(false);
  let settingsOpen = $state(false);
  let currentChatChannelId: number = $state(0);
  let initialChannelSet = $state(false);
  let currentVoiceChannelId: number | null = $state(null);

  /* The server drops every connection into "general" and sends its history with
     the presence response, so the initial pick has to be "general" too — the
     channel list arrives sorted by name, which puts anything sorting ahead of
     it at index 0. The fallback only covers servers seeded without "general". */
  function defaultChannel(list: ChannelInfo[]): ChannelInfo {
    return list.find((c) => c.name === DEFAULT_CHANNEL_NAME) ?? list[0];
  }

  function connectToServer() {
    const url = get(selectedServer) ?? 'ws://localhost:3001/ws';
    const entry = servers.get(url);
    chat.connect(url, async (challenge) => {
      const u = get(session).user;
      if (u) {
        const kp = loadKeyPair();
        chat.sendRaw({
          type: 'presence',
          user: u,
          publicKey: kp.publicKey,
          signature: sign(`presence:${challenge}`, kp.secretKey),
          password: entry?.password,
          invite: entry?.invite,
          appVersion: APP_VERSION,
          status: statuses.chosen(),
          // Re-sent on every connect: it is how a server that predates the
          // bundle, or a restored identity, comes to hold it. See pq-keys.ts.
          pqKeys: pqKeysFromSeed(seedOf(kp), kp.secretKey),
          pqSignature: pqSign(seedOf(kp), `presence:${challenge}`)
        });
      }
      // Presence response already loads history for the default channel,
      // so avoid sending an extra join message which would duplicate chat
      // history on initial connect. Joining is still handled when the
      // user switches channels.
      if (currentChatChannelId > 0) {
        // Reconnecting: the server placed us back in the default channel,
        // so rejoin the channel the user was viewing.
        chat.join(currentChatChannelId);
      }
      // The server dropped us from voice with the old connection, so rejoin
      // the call too rather than sit in it with nobody signaling.
      // A direct call ended with the old connection, though; there is no
      // call left to rejoin.
      if (inVoice && currentVoiceChannelId !== null) {
        if (currentVoiceChannelId < 0) leaveVoice();
        else void joinVoiceChannel(currentVoiceChannelId);
      }
      ping.start();
      await scrollBottom();
    });
  }

  function retryConnect() {
    clearReconnect();
    ping.stop();
    connectToServer();
  }

  /* A connection that was established and then lost retries on its own, with
     backoff; before this every restart or network blip left every member on
     the overlay until they pressed "Try again". A connection that never came
     up does not retry: that is a wrong address, not an outage. Leaving the
     server goes through `chat.disconnect`, whose 'idle' stops the loop. */
  let reconnecting = $state(false);
  let reconnectAttempt = 0;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;

  function clearReconnect() {
    if (reconnectTimer !== null) clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }

  $effect(() => {
    const state = $connection;
    if (state === 'connected' || state === 'idle') {
      reconnecting = false;
      reconnectAttempt = 0;
      clearReconnect();
      return;
    }
    if (state === 'disconnected') reconnecting = true;
    if (!reconnecting || state === 'connecting' || reconnectTimer !== null) return;
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      ping.stop();
      connectToServer();
    }, reconnectDelay(reconnectAttempt++));
  });

  function leaveToServers(message: string | null = null) {
    connectionError.set(message);
    ping.stop();
    chat.disconnect();
    goto('/servers');
  }

  const handleServerError = (msg: Message) => {
    const code = typeof msg.message === 'string' ? msg.message : '';
    const description = describeServerError(code);
    if (isFatalConnectionError(code)) {
      // The server closes the connection after these errors; return to the
      // server list and explain why there.
      leaveToServers(description);
      return;
    }
    // The join was refused after the microphone was already open — drop the
    // half-open session rather than leave the UI showing a channel we are
    // not actually in.
    if (code === 'voice-channel-full') leaveVoice();
    setCommandFeedback(description, 'error');
  };
  chat.on('error', handleServerError);

  const handleForceDisconnect = (msg: Message) => {
    const reason = describeForceDisconnect(msg, get(session).user);
    if (reason) leaveToServers(reason);
  };
  chat.on('force-disconnect', handleForceDisconnect);

  /* The server answers a presence from a different version with the side that
     is behind. Said once per visit to this server: every reconnect repeats
     the presence, and so the answer. */
  let versionWarned = false;
  function handleVersionMismatch(msg: Message) {
    if (versionWarned || (msg.behind !== 'client' && msg.behind !== 'server')) return;
    versionWarned = true;
    const message =
      msg.behind === 'server'
        ? t('version.serverBehind', { version: APP_VERSION })
        : isWebClient
          ? t('version.clientBehindWeb')
          : t('version.clientBehind');
    void dialogs.alert({ title: t('version.mismatchTitle'), message });
  }
  chat.on('version-mismatch', handleVersionMismatch);

  // Moderation and maintenance announcements, which only need saying.
  const noticeHandlers = Object.entries(NOTICES).map(([type, describe]) => {
    const handler = (msg: Message) => {
      const notice = describe(msg, get(session).user);
      if (notice) setCommandFeedback(notice.text, notice.type);
    };
    chat.on(type, handler);
    return [type, handler] as const;
  });

  /* A breakout split moves people between voice channels, and the server can
     only ask: the audio is peer-to-peer, so the client is what tears down the
     old peer connections and joins the room. Ignored while not in voice —
     being asked to move is not a reason to open a microphone. */
  const handleBreakoutMove = (msg: Message) => {
    const target = (msg as { channelId?: unknown }).channelId;
    if (typeof target !== 'number' || !inVoice) return;
    if (currentVoiceChannelId === target) return;
    void joinVoiceChannel(target);
  };
  chat.on('breakout-move', handleBreakoutMove);

  onMount(() => {
    // A message link opened in the browser lands here. The server screen
    // decides whether its server is one we may connect to.
    const opened = parseMessageLink(location.href);
    if (opened) {
      pendingMessageLink.set(opened);
      history.replaceState(history.state, '', location.pathname);
      if (opened.server !== get(selectedServer)) {
        goto('/servers');
        return;
      }
    }
    if (!get(session).user) {
      goto('/login');
      return;
    }
    userRoleIds.reset();
    roleDefinitions.reset();
    channelOverrides.reset();
    profiles.reset();
    expiryTicker = window.setInterval(() => {
      now = Date.now();
    }, 1000);
    connectToServer();
    // Voice hotkeys also fire as OS-level global shortcuts while another
    // window has focus (Tauri shell only; a no-op in the plain browser).
    setCallVoiceHooks({
      join: (id) => void joinVoiceChannel(id),
      // By the time a call ends we may already have moved to a channel.
      leave: (id) => {
        if (inVoice && currentVoiceChannelId === id) leaveVoice();
      }
    });
    setGlobalHotkeyActions({
      toggleMic: toggleMicrophone,
      toggleDeafen: toggleOutput,
      toggleVoice: toggleVoiceChannel
    });
  });

  onDestroy(() => {
    // Leaving the server: park what is in the composer alongside the drafts
    // of the other channels, which the store already holds per server URL.
    drafts.park(channelDraft(currentChatChannelId), message);
    chat.off('history', handleHistory);
    chat.off('message-deleted', handleMessageDeleted);
    chat.off('error', handleServerError);
    chat.off('force-disconnect', handleForceDisconnect);
    chat.off('version-mismatch', handleVersionMismatch);
    for (const [type, handler] of noticeHandlers) chat.off(type, handler);
    chat.off('breakout-move', handleBreakoutMove);
    chat.disconnect();
    if (currentVoiceChannelId !== null) {
      voice.leave(currentVoiceChannelId);
    }
    ping.stop();
    userRoleIds.reset();
    roleDefinitions.reset();
    channelOverrides.reset();
    profiles.reset();
    if (highlightTimer) {
      clearTimeout(highlightTimer);
      highlightTimer = null;
    }
    if (feedbackTimer) {
      clearTimeout(feedbackTimer);
      feedbackTimer = null;
    }
    if (expiryTicker !== null) {
      window.clearInterval(expiryTicker);
      expiryTicker = null;
    }
    clearGlobalHotkeyActions();
    setCallVoiceHooks(null);
  });

  let stopAutoAway: (() => void) | null = null;

  onMount(() => {
    window.addEventListener('keydown', handleGlobalShortcut);
    stopAutoAway = startAutoAway();
  });

  onDestroy(() => {
    clearReconnect();
    window.removeEventListener('keydown', handleGlobalShortcut);
    stopAutoAway?.();
  });

  /**
   * The groups a message pings, for members who may ping groups. Everyone
   * else's `@here` goes out as the plain words it is: the server would refuse
   * the message over a ping that was never offered to them.
   */
  function outgoingGroupMentions(text: string) {
    return $can(PERMISSIONS.MENTION_GROUPS) ? groupMentionsIn(text, $roleDefinitions) : null;
  }

  function sendText() {
    const trimmed = message.trim();
    if (trimmed === '') return;
    if (trimmed.startsWith('/')) {
      runSlashCommand(trimmed);
      message = '';
      return;
    }
    const replyTarget = typeof replyingTo?.id === 'number' ? replyingTo.id : undefined;
    // The quoted snippet is passed along because an encrypted channel gives
    // the server no plaintext to build one from; it travels sealed instead.
    const error = chat.send(
      $session.user ?? 'anon',
      message,
      replyTarget,
      replyingTo?.text,
      outgoingGroupMentions(message)
    );
    if (error) {
      setCommandFeedback(error, 'error');
      return;
    }
    replyingTo = null;
    message = '';
  }

  async function sendFile() {
    const file = pendingFile;
    if (!file) return;
    const base = httpBaseFromWs(get(selectedServer) ?? 'ws://localhost:3001/ws');
    const result = await uploadAttachment(
      base,
      file,
      $uploadConfig.maxBytes,
      currentChannelEncrypted
    );
    const spoiler = pendingSpoiler;
    clearPendingFile();
    const error = result.ok
      ? chat.sendUpload($session.user ?? 'anon', {
          ...result.content,
          ...(spoiler && 'image' in result.content ? { spoiler: true } : {})
        })
      : result.message;
    if (error) setCommandFeedback(error, 'error');
  }

  async function send() {
    // The server rejects sends without SEND_MESSAGES; mirror that here so
    // hotkeys and slash commands can't bypass the disabled composer.
    if (!get(can)(PERMISSIONS.SEND_MESSAGES)) return;
    const hasMessage = message.trim() !== '';
    if (!pendingFile && !hasMessage) return;
    // Slow mode is enforced server-side, which would bounce the message back
    // as an error *after* clearing the composer. Naming the wait up front
    // keeps what the user typed. Members who can manage messages are exempt
    // there, so they are exempt here too.
    if (!get(can)(PERMISSIONS.MANAGE_MESSAGES)) {
      const wait = slowModeWait();
      if (wait > 0) {
        setCommandFeedback(t('chatPage.slowMode', { seconds: wait }), 'error');
        return;
      }
    }
    if (pendingFile) await sendFile();
    if (hasMessage) sendText();
  }

  function runSlashCommand(raw: string) {
    clearCommandFeedback();
    const command = parseSlashCommand(raw);
    const currentUser = get(session).user;
    switch (command.kind) {
      case 'none':
        return;
      case 'error':
        setCommandFeedback(command.message, 'error');
        return;
      case 'help':
        openHelp();
        return;
      case 'reminders':
        openReminders();
        return;
      case 'send': {
        const sendError = chat.send(currentUser ?? 'anon', command.text);
        if (sendError) setCommandFeedback(sendError, 'error');
        return;
      }
      case 'tts': {
        const sendError = chat.sendTts(currentUser ?? 'anon', command.text);
        if (sendError) setCommandFeedback(sendError, 'error');
        return;
      }
      case 'topic':
        channelTopics.setTopic(currentChatChannelId, command.topic);
        setCommandFeedback(
          t(command.topic ? 'chatPage.topicUpdated' : 'chatPage.topicCleared')
        );
        return;
      case 'status':
        statuses.setSelf(command.status, true);
        setCommandFeedback(t('chatPage.statusSet', { status: STATUS_LABELS[command.status] }));
        return;
      case 'ephemeral': {
        if (!currentUser) {
          setCommandFeedback(t('chatPage.signedOut'), 'error');
          return;
        }
        const expires = new Date(Date.now() + command.seconds * 1000);
        const ephemeralError = chat.sendEphemeral(currentUser, command.text, expires.toISOString());
        if (ephemeralError) {
          setCommandFeedback(ephemeralError, 'error');
          return;
        }
        const duration = describeDuration(command.seconds);
        setCommandFeedback(
          command.clampNote
            ? t('chatPage.ephemeralWithNote', { duration, note: command.clampNote })
            : t('chatPage.ephemeral', { duration })
        );
        return;
      }
      case 'poll': {
        // Cosmetic: the server refuses it too, but only after the composer
        // has been cleared.
        if (currentChannelEncrypted) {
          setCommandFeedback(describeServerError('cannot-poll-encrypted'), 'error');
          return;
        }
        const pollError = chat.sendPoll(currentUser ?? 'anon', command.question, command.options);
        if (pollError) setCommandFeedback(pollError, 'error');
        return;
      }
      case 'purge':
        void confirmPurge(command.count);
        return;
      case 'search':
        openSearch(command.query);
        if (command.query) {
          tick().then(() => searchOverlay?.triggerSearch());
        }
        return;
      case 'remind':
        chat.setReminder(command.text, command.at.toISOString());
        setCommandFeedback(t('chatPage.reminderSet', { when: describeWhen(command.at.toISOString()) }));
        return;
      case 'schedule': {
        // Sealed here for an encrypted channel, which is why this goes
        // through the chat store rather than a raw frame.
        const scheduleError = chat.scheduleMessage(
          currentChatChannelId,
          command.text,
          command.at.toISOString()
        );
        if (scheduleError) {
          setCommandFeedback(scheduleError, 'error');
          return;
        }
        setCommandFeedback(t('chatPage.scheduled', { when: describeWhen(command.at.toISOString()) }));
        return;
      }
    }
  }

  async function confirmPurge(count: number) {
    const confirmed = await dialogs.confirm({
      title: t('chatPage.purgeTitle', { count }),
      message: t('chatPage.purgeMessage', { count }),
      confirmLabel: t('chatPage.purgeConfirm'),
      danger: true
    });
    // The server checks the permission; without it the answer is an error.
    if (confirmed) chat.sendRaw({ type: 'purge-channel-messages', count });
  }

  function openSearch(initialQuery = '') {
    clearCommandFeedback();
    searchOpen = true;
    searchOverlay?.openWith(initialQuery);
  }

  function closeSearch() {
    searchOpen = false;
  }

  function handleSearchResult(msg: Message) {
    if (typeof msg.id !== 'number') return;
    // An `in:` search can answer from another channel.
    if (typeof msg.channelId === 'number') joinChannel(msg.channelId);
    focusMessage(msg.id);
  }

  function doSearch(query: string) {
    const parsed = parseSearchQuery(query, $channels);
    if ('error' in parsed) return Promise.reject(new Error(parsed.error));
    const channelId = parsed.channelId ?? currentChatChannelId;
    return chat.search(channelId, parsed.text, 50, parsed.filters);
  }

  /**
   * Open a wiki page hit. Results always come from the current channel, so
   * the only question is whether the wiki view is already mounted: it
   * captures its page on mount, so an open one is navigated through itself.
   */
  function handleSearchPage(slug: string) {
    if (wikiOpen) {
      void wikiView?.openPage(slug);
      return;
    }
    openWikiPage(null, slug);
  }

  function joinChannel(id: number) {
    if (id === currentChatChannelId) return;
    // Park the half-typed sentence under the channel being left and restore
    // whatever was parked for the one being entered. One composer serves
    // every channel, so without this the text follows the user across.
    drafts.park(channelDraft(currentChatChannelId), message);
    wikiInitialSlug = null;
    currentChatChannelId = id;
    message = drafts.take(channelDraft(id));
    unreadMarkerAfterId = unread.getLastRead(id);
    unread.setActive(id);
    replyingTo = null;
    closeThread();
    loadingHistory = false;
    chat.clear();
    chat.join(id);
    scrollBottom();
  }

  function toggleWiki() {
    if (wikiOpen) {
      wikiOpen = false;
      wikiInitialSlug = null;
    } else {
      wikiOpen = true;
    }
  }

  /**
   * Open the wiki at a page, switching channels first for
   * `[[channel/page]]` links. Called from wikilinks in chat messages and
   * from cross-channel links inside the wiki view.
   */
  function openWikiPage(channelName: string | null, slug: string) {
    if (channelName && channelName !== currentChatChannelName) {
      const target = $channels.find((c) => c.name === channelName);
      if (!target) {
        void dialogs.alert({
          title: t('wiki.title'),
          message: t('chatPage.wikiChannelMissing', { channel: channelName })
        });
        return;
      }
      joinChannel(target.id);
    }
    wikiInitialSlug = slug;
    wikiOpen = true;
  }

  /**
   * Forward a message to another channel or into a direct message.
   *
   * The two destinations take different routes and have to: a channel forward
   * is a server-side copy, so only the ids are sent and the attribution is the
   * server's; a DM is end-to-end encrypted, so the copy is composed and sealed
   * here instead. See `src/lib/chat/forward.ts`.
   */
  async function forwardMessage(msg: Message) {
    const messageId = typeof msg.id === 'number' ? msg.id : null;
    if (messageId === null) return;

    const me = $session.user;
    // Conversations already open first — they are who a forward usually goes
    // to — then everyone else this server knows, online or not.
    const peers = [...Object.keys($dmConversations), ...$onlineUsers, ...$offlineUsers].filter(
      (peer, index, all) => peer !== me && all.indexOf(peer) === index
    );
    const options = forwardOptions({
      channels: $channels,
      currentChannelId: currentChatChannelId,
      peers,
      displayName: $displayNames
    });
    if (options.length === 0) {
      void dialogs.alert({
        title: t('chatPage.forwardTitle'),
        message: t('chatPage.forwardNowhere')
      });
      return;
    }

    const target = parseForwardTarget(
      await dialogs.select({
        title: t('chatPage.forwardTitle'),
        message: t('chatPage.forwardMessage'),
        options,
        confirmLabel: t('chatPage.forward')
      })
    );
    if (!target) return;

    if (target.kind === 'channel') {
      const error = chat.forward(messageId, target.channelId);
      if (error) {
        setCommandFeedback(error, 'error');
        return;
      }
      const name = $channels.find((channel) => channel.id === target.channelId)?.name ?? '';
      setCommandFeedback(t('chatPage.forwardedToChannel', { channel: name }));
      return;
    }

    const error = await chat.sendDm(
      target.user,
      forwardedDmText(msg, currentChatChannelName, $displayNames)
    );
    if (error) {
      void dialogs.alert({ title: t('chatPage.notSent'), message: error });
      return;
    }
    setCommandFeedback(t('chatPage.forwardedToUser', { name: $displayNames(target.user) }));
  }

  /** Flag a message to the moderators, with an optional reason. */
  async function reportMessage(msg: Message) {
    if (typeof msg.id !== 'number') return;
    const reason = await dialogs.prompt({
      title: t('chatPage.reportTitle'),
      message: t('chatPage.reportMessage'),
      label: t('chatPage.reportReason'),
      multiline: true,
      maxLength: MAX_REPORT_REASON_LENGTH,
      confirmLabel: t('chatPage.reportConfirm'),
      required: false
    });
    if (reason === null) return;
    chat.sendRaw({ type: 'report-message', messageId: msg.id, reason: reason.trim() });
  }

  /** Jump to the original of a forwarded message, switching channels first. */
  async function copyMessageLink(msg: Message) {
    const server = get(selectedServer);
    if (typeof msg.id !== 'number' || !server) return;
    const link = createMessageLink(
      { server, channel: currentChatChannelId, message: msg.id },
      isWebClient ? location.origin : undefined
    );
    try {
      await navigator.clipboard.writeText(link);
      setCommandFeedback(t('chatPage.linkCopied'));
    } catch (e) {
      console.error('Failed to copy message link', e);
      setCommandFeedback(t('chatPage.linkCopyFailed'), 'error');
    }
  }

  /**
   * Follow a message link. One for this server jumps in place; one for
   * another server in the list goes through the server screen, which
   * connects there and leaves the jump to `pendingMessageLink`.
   */
  function openMessageLink(link: MessageLink) {
    if (link.server === get(selectedServer)) {
      if (!$channels.some((channel) => channel.id === link.channel)) {
        setCommandFeedback(t('chatPage.linkHiddenChannel'), 'error');
        return;
      }
      joinChannel(link.channel);
      focusMessage(link.message);
      return;
    }
    if (!servers.get(link.server)) {
      setCommandFeedback(t('chatPage.linkUnknownServer'), 'error');
      return;
    }
    pendingMessageLink.set(link);
    leaveToServers();
  }

  /* Delegated from the message list, ahead of the opener that would hand an
     external link to the system browser. */
  function handleMessageListClick(event: MouseEvent) {
    const anchor = (event.target as HTMLElement | null)?.closest?.('a[href]');
    if (!anchor) return;
    const link = parseMessageLink((anchor as HTMLAnchorElement).href);
    if (!link) return;
    event.preventDefault();
    event.stopPropagation();
    openMessageLink(link);
  }

  // Attached rather than an `onclick` on the list: links are the only thing
  // in it to activate, and they bring their own keyboard handling.
  $effect(() => {
    const list = messagesContainer;
    if (!list) return;
    list.addEventListener('click', handleMessageListClick);
    return () => list.removeEventListener('click', handleMessageListClick);
  });

  function focusForwardedSource(origin: ForwardInfo) {
    if (!$channels.some((channel) => channel.id === origin.channelId)) return;
    joinChannel(origin.channelId);
    focusMessage(origin.id);
  }

  function startReply(msg: Message) {
    if (typeof msg.id !== 'number') return;
    replyingTo = msg;
    composer?.focusInput();
  }

  function cancelReply() {
    replyingTo = null;
  }

  function openThread(rootId: number) {
    threadRootId = rootId;
    chat.loadThread(rootId);
  }

  function closeThread() {
    threadRootId = null;
  }

  function sendThreadReply(text: string) {
    if (threadRootId === null) return;
    const root = $chat.find((m) => m.id === threadRootId);
    const error = chat.send(
      $session.user ?? 'anon',
      text,
      threadRootId,
      root?.text,
      outgoingGroupMentions(text)
    );
    if (error) setCommandFeedback(error, 'error');
  }

  function openDm(user: string) {
    if (user === $session.user) return;
    closeThread();
    dm.open(user);
    chat.markDmRead(user);
    chat.loadDmHistory(user);
  }

  function handleComposerInput() {
    if (message.trim().length > 0) {
      chat.sendTyping();
    }
  }

  function leaveVoice() {
    if (currentVoiceChannelId !== null) {
      voice.leave(currentVoiceChannelId);
    }
    inVoice = false;
    resetVoicePermissions();
    // Neither a screen share nor a camera can outlive the voice session —
    // stop our own captures and close every share we were watching.
    stopScreenShare();
    leaveScreenShareAsViewer();
    void stopCamera();
  }

  /**
   * Toggle a share on the stage. Watching several at once is the point, so
   * this only ever adds or removes the one share that was clicked; a second
   * click on a share we already watch closes it and leaves the rest running.
   */
  async function handleViewScreenShare(userId: string) {
    try {
      if (!$session.user || currentVoiceChannelId === null) {
        await dialogs.alert({
          title: t('chatPage.joinVoiceTitle'),
          message: t('chatPage.joinVoiceMessage')
        });
        return;
      }

      // Our own share needs no peer connection — show/hide the local preview.
      if (userId === $session.user) {
        toggleScreenSharePreview();
        return;
      }

      if ($watchedScreenShares.includes(userId)) {
        closeScreenShare(userId);
        return;
      }

      await openScreenShare(userId, $session.user, currentVoiceChannelId);
    } catch (error) {
      closeScreenShare(userId);
      console.error('Failed to view screen share:', error);
      dialogs.alert({
        title: t('chatPage.shareUnavailableTitle'),
        message: t('chatPage.shareUnavailableMessage')
      });
    }
  }

  function leaveServer() {
    chat.disconnect();
    if (currentVoiceChannelId !== null) {
      voice.leave(currentVoiceChannelId);
    }
    selectedServer.set(null);
    goto('/servers');
  }

  async function joinVoiceChannel(id: number) {
    if (!$session.user) return;
    // Without an SFU the setting cannot be kept, and joining would show our
    // address to everyone in the call; that is the user's call, not ours.
    if (
      $alwaysViaServer &&
      $serverRelay === 'off' &&
      !(await dialogs.confirm({
        title: t('chatPage.p2pOnlyTitle'),
        message: t('chatPage.p2pOnlyMessage'),
        confirmLabel: t('chatPage.p2pOnlyConfirm')
      }))
    ) {
      return;
    }
    if (inVoice && currentVoiceChannelId !== null) {
      // Switching channels ends the old voice session and with it any
      // running screen share or camera and every share we were watching
      // (all bound to the old channel).
      stopScreenShare();
      leaveScreenShareAsViewer();
      void stopCamera();
      voice.leave(currentVoiceChannelId);
    }
    const info = $voiceChannels.find((vc) => vc.id === id);
    try {
      await voice.join($session.user, id, info);
    } catch (error) {
      console.error('Failed to join voice channel', error);
      inVoice = false;
      setCommandFeedback(t('chatPage.micFailed'), 'error');
      return;
    }
    currentVoiceChannelId = id;
    inVoice = true;
    scrollBottom();
  }

  let userMenu: UserMenu | undefined = $state();
  let channelMenu: ChannelMenu | undefined = $state();

  let volumeMenuOpen = $state(false);
  let volumeMenuX = $state(0);
  let volumeMenuY = $state(0);
  let volumeMenuUser: string | null = $state(null);

  function closeVolumeMenu() {
    volumeMenuOpen = false;
    volumeMenuUser = null;
  }

  function openUserVolumeMenu(event: MouseEvent, user: string) {
    event.preventDefault();
    event.stopPropagation();
    volumeMenuX = event.clientX;
    volumeMenuY = event.clientY;
    volumeMenuUser = user;
    volumeMenuOpen = true;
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

  let serverDashboardOpen = $state(false);

  function openServerDashboard() {
    serverDashboardOpen = true;
  }

  function closeServerDashboard() {
    serverDashboardOpen = false;
  }

  /** The member whose profile is open, or null. Works for the own profile
      too, where the modal doubles as the profile editor. */
  let profileUser: string | null = $state(null);

  function openProfile(user: string) {
    profileUser = user;
  }

  function closeProfile() {
    profileUser = null;
  }

  async function editTopic() {
    const existing = $channelTopics[currentChatChannelId] ?? '';
    const input = await dialogs.prompt({
      title: t('chatPage.topicTitle'),
      message: t('chatPage.topicMessage'),
      initial: existing,
      placeholder: t('chatPage.topicPlaceholder'),
      maxLength: MAX_TOPIC_LENGTH,
      confirmLabel: t('chatPage.save'),
      required: false
    });
    if (input === null) return;
    channelTopics.setTopic(currentChatChannelId, input);
  }

  async function editChatMessage(msg: Message) {
    if (typeof msg.id !== 'number' || typeof msg.text !== 'string') return;
    const input = await dialogs.prompt({
      title: t('chatPage.editTitle'),
      initial: msg.text,
      multiline: true,
      confirmLabel: t('chatPage.save')
    });
    if (input === null) return;
    const trimmed = input.trim();
    if (trimmed === '' || input === msg.text) return;
    const error = chat.edit(msg.id, input);
    if (error) setCommandFeedback(error, 'error');
  }

  function editLastMessage() {
    const msg = lastEditableMessage(channelMessages, $session.user);
    if (msg) editChatMessage(msg);
  }

  function isMessagePinned(msg: Message): boolean {
    if (typeof msg.id !== 'number') return false;
    return pinned.isPinned(currentChatChannelId, msg.id);
  }

  function togglePinMessage(msg: Message) {
    if (typeof msg.id !== 'number') return;
    // Pins live on the server; the resulting `pins` broadcast updates the store.
    if (isMessagePinned(msg)) {
      chat.sendRaw({ type: 'unpin-message', messageId: msg.id });
    } else {
      chat.sendRaw({ type: 'pin-message', messageId: msg.id });
    }
  }

  let savedIds = $derived(new Set($savedMessages.map((entry) => entry.id)));

  function toggleSaveMessage(msg: Message) {
    const entry = savedEntry(msg, currentChatChannelId, currentChannelEncrypted);
    if (entry) toggleSavedMessage(entry);
  }

  async function deleteChatMessage(msg: Message) {
    if (typeof msg.id !== 'number') return;
    const confirmed = await dialogs.confirm({
      title: t('chatPage.deleteTitle'),
      message: t('chatPage.deleteMessage'),
      confirmLabel: t('chatPage.delete'),
      danger: true
    });
    if (!confirmed) return;
    chat.delete(msg.id, sealedUploadKeys(msg));
  }

  function highlightMessageById(messageId: number): boolean {
    if (!messagesContainer) return false;
    const element = messagesContainer.querySelector<HTMLDivElement>(`[data-message-id="${messageId}"]`);
    if (!element) return false;
    element.scrollIntoView({ behavior: 'smooth', block: 'center' });
    highlightedMessageId = messageId;
    if (highlightTimer) {
      clearTimeout(highlightTimer);
    }
    highlightTimer = setTimeout(() => {
      if (highlightedMessageId === messageId) {
        highlightedMessageId = null;
      }
    }, 2000);
    return true;
  }

  function focusMessage(messageId: number) {
    if (!Number.isFinite(messageId)) return;
    if (highlightMessageById(messageId)) return;
    pendingScrollToMessage = messageId;
    chat.loadHistory(currentChatChannelId, messageId + 1, 200);
  }

  function toggleMicrophone() {
    // Listen-only channels (no Talk permission) can never unmute.
    if (!get(canSpeak)) {
      microphoneMuted.set(true);
      return;
    }
    microphoneMuted.update(muted => !muted);
  }

  function toggleOutput() {
    outputMuted.update(muted => !muted);
  }

  /** Leave the current voice channel, or join the last/first one. */
  function toggleVoiceChannel() {
    if (inVoice) {
      leaveVoice();
    } else {
      const channels = $voiceChannels;
      if (channels.length) {
        joinVoiceChannel(currentVoiceChannelId ?? channels[0].id);
      }
    }
  }

  function handleGlobalShortcut(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    const combo = eventToCombo(event);
    if (!combo) return;

    const action = (Object.entries($hotkeys) as Array<[HotkeyActionId, string | null]>).find(
      ([, bound]) => bound === combo
    )?.[0];
    if (!action) return;

    // A binding without a real modifier (e.g. plain "M") must not fire while
    // the user is typing a message.
    if (isTextInputTarget(event.target) && !firesWhileTyping(combo)) return;

    event.preventDefault();
    switch (action) {
      case 'toggleMic':
        toggleMicrophone();
        break;
      case 'toggleDeafen':
        toggleOutput();
        break;
      case 'toggleVoice':
        toggleVoiceChannel();
        break;
      case 'openSearch':
        openSearch();
        break;
      case 'openSettings':
        openSettings();
        break;
      case 'openHelp':
        openHelp();
        break;
    }
  }

  let messagesContainer: HTMLDivElement | undefined = $state();
  async function scrollBottom() {
    await tick();
    if (messagesContainer) {
      setScrollTop(messagesContainer.scrollHeight);
    }
  }
  let lastNewestId: number | null = null;
  let loadingHistory = $state(false);
  let prevHeight = 0;
  let programmaticScroll = false;

  function earliestId(): number | null {
    let min: number | null = null;
    for (const m of $chat) {
      if (m.channelId === currentChatChannelId && typeof m.id === 'number') {
        if (min === null || m.id! < min) min = m.id as number;
      }
    }
    return min;
  }

  function setScrollTop(value: number) {
    if (!messagesContainer) return;
    programmaticScroll = true;
    messagesContainer.scrollTop = value;
    requestAnimationFrame(() => { programmaticScroll = false; });
  }

  function onScroll() {
    if (!messagesContainer || loadingHistory || programmaticScroll) return;
    if (messagesContainer.scrollTop < 100) {
      const id = earliestId();
      if (id !== null && id > 1) {
        loadingHistory = true;
        prevHeight = messagesContainer.scrollHeight;
        chat.loadHistory(currentChatChannelId, id);
      }
    }
  }

  const handleHistory = async () => {
    await tick();
    // Only a page we asked for by scrolling up keeps its reading position.
    // Others (a channel join, a resync after lag) were placed by the
    // stick-to-bottom effect, and `prevHeight` is stale for them.
    if (messagesContainer && loadingHistory) {
      setScrollTop(messagesContainer.scrollHeight - prevHeight);
    }
    loadingHistory = false;
    if (pendingScrollToMessage !== null) {
      const target = pendingScrollToMessage;
      if (highlightMessageById(target)) {
        pendingScrollToMessage = null;
      }
    }
  };
  chat.on('history', handleHistory);

  const handleMessageDeleted = (event: Message) => {
    const messageId = (event.id as number | undefined) ?? (event.messageId as number | undefined);
    const channelId = event.channelId ?? currentChatChannelId;
    if (typeof messageId !== 'number') return;
    pinned.removeMessage(channelId, messageId);
    if (highlightedMessageId === messageId) {
      highlightedMessageId = null;
    }
    if (pendingScrollToMessage === messageId) {
      pendingScrollToMessage = null;
    }
  };
  chat.on('message-deleted', handleMessageDeleted);

  /* Post-render scroll maintenance: honour a pending scroll-to-message and
     stick to the bottom when new messages arrive in the current channel.
     Keyed on the newest message, not the count: the store caps the list, so
     once it is full a new message leaves the count unchanged. */
  $effect(() => {
    const handledPending =
      pendingScrollToMessage !== null && highlightMessageById(pendingScrollToMessage);
    if (handledPending) {
      pendingScrollToMessage = null;
    }
    if (messagesContainer) {
      const newest = channelMessages.at(-1)?.id ?? null;
      if (newest !== lastNewestId) {
        lastNewestId = newest;
        if (!loadingHistory && !handledPending) {
          setScrollTop(messagesContainer.scrollHeight);
        }
      }
    }
  });

  let serverStrength = $derived(pingToStrength($ping));
  let statusMap = $derived(mergeStatuses($statuses, $onlineUsers, $offlineUsers));
  // Whether the current user can reach the server dashboard at all: any
  // management capability qualifies.
  let currentUserCanManage = $derived(
    $can(PERMISSIONS.MANAGE_MESSAGES) ||
      $can(PERMISSIONS.MANAGE_CHANNELS) ||
      $can(PERMISSIONS.MANAGE_WIKI) ||
      $can(PERMISSIONS.MANAGE_ROLES) ||
      $can(PERMISSIONS.MANAGE_EMOJIS) ||
      $can(PERMISSIONS.MANAGE_SERVER) ||
      $can(PERMISSIONS.KICK_MEMBERS) ||
      $can(PERMISSIONS.BAN_MEMBERS) ||
      $can(PERMISSIONS.MUTE_MEMBERS)
  );
  $effect(() => {
    if ($channels.length && !$channels.some((c) => c.id === currentChatChannelId)) {
      // Same swap as joinChannel: this fires on the first channel list and
      // whenever the channel being viewed is deleted underneath the user.
      drafts.park(channelDraft(currentChatChannelId), message);
      currentChatChannelId = defaultChannel($channels).id;
      message = drafts.take(channelDraft(currentChatChannelId));
      unreadMarkerAfterId = unread.getLastRead(currentChatChannelId);
      unread.setActive(currentChatChannelId);
      loadingHistory = false;
      // On the first pass the server already placed us in the default
      // channel, so only record it; a join here would double the history.
      chat.join(currentChatChannelId, initialChannelSet);
      initialChannelSet = true;
    }
  });
  // A link that brought us to this server jumps once the channel list is in
  // and the server has placed us in its default channel.
  $effect(() => {
    const link = $pendingMessageLink;
    if (!link || !initialChannelSet || link.server !== get(selectedServer)) return;
    pendingMessageLink.set(null);
    openMessageLink(link);
  });
  let currentChatChannelName = $derived($channels.find(c => c.id === currentChatChannelId)?.name ?? '');
  let currentChannelEncrypted = $derived(
    $channels.find((c) => c.id === currentChatChannelId)?.e2ee === true
  );
  // The channel is encrypted but no key of ours has arrived: either nobody has
  // opened one yet, or no member has been online to wrap it for us. Composing
  // is blocked rather than silently failing at send time.
  let currentChannelKeyPending = $derived(
    currentChannelEncrypted &&
      !($channelKeys[currentChatChannelId]?.keys?.[$channelKeys[currentChatChannelId]?.epoch ?? -1])
  );
  // Every camera on in the voice channel we are in: our own preview first,
  // then each peer whose camera the server announced. A peer with no stream
  // yet is still listed — the tile says "Connecting…" rather than appearing a
  // second later, which is the same reason a watched share gets a placeholder.
  let webcamTiles = $derived.by<WebcamTile[]>(() => {
    if (!inVoice || currentVoiceChannelId === null) return [];
    const tiles: WebcamTile[] = [];
    if ($localCameraStream) {
      tiles.push({
        key: 'self',
        userId: $session.user ?? '',
        stream: $localCameraStream,
        isSelf: true
      });
    }
    for (const user of $activeWebcams[currentVoiceChannelId] ?? []) {
      if (user === $session.user) continue;
      tiles.push({ key: `peer:${user}`, userId: user, stream: $voiceVideo[user] ?? null, isSelf: false });
    }
    return tiles;
  });
  let channelMessages = $derived($chat.filter((m) => m.channelId === currentChatChannelId));
  let messageBlocks = $derived(buildMessageBlocks(channelMessages, {
    unreadAfterId: unreadMarkerAfterId,
    currentUser: $session.user
  }));
  let pinnedEntries = $derived($pinned[currentChatChannelId] ?? []);
  // Everything rendered in the active channel counts as read.
  $effect(() => {
    const latest = latestMessageId(channelMessages);
    if (latest !== null) chat.markRead(currentChatChannelId, latest);
  });
  let typingLabel = $derived(
    describeTyping($typing[currentChatChannelId] ?? {}, $session.user, now, $displayNames)
  );
  let threadReplyCounts = $derived(countThreadReplies(channelMessages));
  let threadMessages = $derived(
    threadRootId === null ? [] : mergeThreadMessages(threadRootId, $threadData, channelMessages)
  );
  let currentTopic = $derived($channelTopics[currentChatChannelId] ?? '');
</script>

  <div class="page">
    <ChannelSidebar
      {currentChatChannelId}
      {currentVoiceChannelId}
      {inVoice}
      {serverStrength}
      onJoinChannel={joinChannel}
      onJoinVoiceChannel={joinVoiceChannel}
      onOpenChannelMenu={(event, id, voice) => channelMenu?.openChannel(event, id, voice)}
      onOpenCategoryMenu={(event, category) => channelMenu?.openCategory(event, category)}
      onOpenUserVolumeMenu={openUserVolumeMenu}
      onViewScreenShare={handleViewScreenShare}
      onLeaveVoice={leaveVoice}
      onToggleMicrophone={toggleMicrophone}
      onToggleOutput={toggleOutput}
    />
    <SidebarResizer width={leftSidebarWidth} side="left" label={t('chatPage.resizeChannels')} />
    <div
      class="chat"
      {@attach fileDrop({ onFile: setPendingFile, onActiveChange: (active) => (dragActive = active) })}
    >
      {#if dragActive}
        <div class="drop-overlay" aria-hidden="true">
          <span>{t('chatPage.dropFileToUpload')}</span>
        </div>
      {/if}
      <ChatHeader
        channelId={currentChatChannelId}
        channelName={currentChatChannelName}
        topic={currentTopic}
        encrypted={currentChannelEncrypted}
        {serverStrength}
        {statusMap}
        onEditTopic={editTopic}
        onOpenSearch={() => openSearch()}
        onOpenReminders={openReminders}
        onOpenMentions={openMentions}
        onOpenSaved={openSaved}
        mentionsUnseen={$mentionInbox.unseen}
        reminderAttention={$scheduledAttention}
        onOpenSettings={openSettings}
        {wikiOpen}
        onToggleWiki={toggleWiki}
        showServerDashboard={currentUserCanManage}
        onOpenServerDashboard={openServerDashboard}
        onLeaveServer={leaveServer}
        onLogout={logout}
        onOpenProfile={() => $session.user && openProfile($session.user)}
      />
      <SettingsModal open={settingsOpen} close={closeSettings} />
      <ServerDashboardModal
        open={serverDashboardOpen}
        close={closeServerDashboard}
        permissions={$myPermissions}
      />
      <SchedulePanel
        open={remindersOpen}
        close={closeReminders}
        onOpenMessage={openMessageIn}
      />
      <MentionsInbox open={mentionsOpen} close={closeMentions} onOpenMessage={openMessageIn} />
      <SavedMessages open={savedOpen} close={closeSaved} onOpenMessage={openMessageIn} />
      <UserProfileModal
        open={profileUser !== null}
        user={profileUser}
        close={closeProfile}
        onOpenDm={openDm}
      />
      <HelpOverlay bind:this={helpOverlay} open={helpOpen} onClose={closeHelp} />
      <SearchOverlay
        bind:this={searchOverlay}
        open={searchOpen}
        onClose={closeSearch}
        onSearch={doSearch}
        onFocusResult={handleSearchResult}
        onOpenPage={handleSearchPage}
        encrypted={currentChannelEncrypted}
        {now}
      />
      {#if wikiOpen}
        <!-- Edit affordances follow the MANAGE_WIKI permission; the server
             enforces the same gate on every wiki mutation. -->
        {#key currentChatChannelId}
          <WikiView
            bind:this={wikiView}
            channelId={currentChatChannelId}
            channelName={currentChatChannelName}
            canEdit={$can(PERMISSIONS.MANAGE_WIKI)}
            initialSlug={wikiInitialSlug}
            onCrossChannel={openWikiPage}
          />
        {/key}
      {:else}
      {#if webcamTiles.length > 0}
        <WebcamStage tiles={webcamTiles} />
      {/if}
      <PinnedBar
        entries={pinnedEntries}
        messages={channelMessages}
        onFocusMessage={focusMessage}
      />
      <div class="messages-shell">
        <div
          class="messages"
          bind:this={messagesContainer}
          onscroll={onScroll}
          {@attach wikilinks({
            channelName: currentChatChannelName,
            onNavigate: (nav) => openWikiPage(nav.channel, nav.slug)
          })}
        >
          {#each messageBlocks as block (block.key)}
            {#if block.kind === 'separator'}
              <div class="day-separator" role="separator" aria-label={t('chatPage.messagesFrom', { day: block.label })}>
                <span>{block.label}</span>
              </div>
            {:else if block.kind === 'unread'}
              <div class="unread-divider" role="separator" aria-label={t('chatPage.newMessages')}>
                <span>{t('chatPage.new')}</span>
              </div>
            {:else if block.kind === 'message'}
              <MessageItem
                message={block.message}
                links={block.links}
                continuation={block.continuation}
                {now}
                highlighted={highlightedMessageId === block.message.id}
                pinned={isMessagePinned(block.message)}
                saved={typeof block.message.id === 'number' && savedIds.has(block.message.id)}
                replyCount={typeof block.message.id === 'number'
                  ? (threadReplyCounts.get(block.message.id) ?? 0)
                  : 0}
                canEdit={canEditMessage(block.message, $session.user)}
                canDelete={canDeleteMessage(
                  block.message,
                  $session.user,
                  $can(PERMISSIONS.MANAGE_MESSAGES)
                )}
                onFocusMessage={focusMessage}
                onFocusForwarded={focusForwardedSource}
                onReply={startReply}
                onForward={forwardMessage}
                onRemind={remindAboutMessage}
                onCopyLink={copyMessageLink}
                onEdit={editChatMessage}
                onTogglePin={togglePinMessage}
                onToggleSave={toggleSaveMessage}
                onDelete={deleteChatMessage}
                canReport={!!block.message.user && block.message.user !== $session.user}
                onReport={reportMessage}
                onOpenEmojiPicker={openEmojiPicker}
                onToggleReaction={toggleReaction}
                onOpenThread={openThread}
                onOpenProfile={openProfile}
              />
            {/if}
          {:else}
            <div class="channel-empty">
              <h3>{t('chatPage.welcome', { channel: currentChatChannelName })}</h3>
              <p>{t('chatPage.thisIsTheBeginning')}</p>
            </div>
          {/each}
        </div>
      </div>
      <MessageComposer
        bind:this={composer}
        bind:value={message}
        {replyingTo}
        {typingLabel}
        {commandFeedback}
        {commandFeedbackType}
        {pendingFile}
        {previewUrl}
        bind:spoiler={pendingSpoiler}
        canSend={$can(PERMISSIONS.SEND_MESSAGES)}
        encrypted={currentChannelEncrypted}
        keyPending={currentChannelKeyPending}
        onSend={send}
        onInput={handleComposerInput}
        onCancelReply={cancelReply}
        onEditLast={editLastMessage}
        onFileSelected={setPendingFile}
      />
      {/if}

      {#if threadRootId !== null}
        <ConversationPanel
          kind="thread"
          title={t('chatPage.thread')}
          messages={threadMessages}
          emptyText={t('chatPage.loadingThread')}
          placeholder={t('chatPage.replyInThread')}
          onSend={sendThreadReply}
          onClose={closeThread}
          draftKey={threadDraft(threadRootId)}
          emphasize={(msg) => msg.id === threadRootId}
        />
      {/if}

      <DmPanel />
      <CallBanner />

      {#each $voice as peer (peer.id)}
        <!-- A call is meant to be heard the moment a peer connects. -->
        <!-- svelte-ignore a11y_autoplay -->
        <audio autoplay {@attach remoteAudio({ stream: peer.stream, userId: peer.id })}></audio>
      {/each}
    </div>
    <SidebarResizer width={rightSidebarWidth} side="right" label={t('chatPage.resizeUsers')} />
    <UserList
      {statusMap}
      onUserContextMenu={(event, user) => userMenu?.open(event, user)}
      onOpenProfile={openProfile}
    />
</div>

<ChannelMenu bind:this={channelMenu} />
<UserMenu bind:this={userMenu} onOpenProfile={openProfile} onOpenDm={openDm} />

<VolumeMenu
  open={volumeMenuOpen}
  x={volumeMenuX}
  y={volumeMenuY}
  user={volumeMenuUser}
  onClose={closeVolumeMenu}
/>

<EmojiPicker
  open={emojiPickerOpen}
  x={emojiPickerX}
  y={emojiPickerY}
  onPick={pickReaction}
  onClose={closeEmojiPicker}
/>

<!-- Every share being watched, each in its own floating window over the app;
     our own capture joins them as a corner preview while sharing. -->
{#if $screenShareTiles.length > 0}
  <ScreenShareLayer tiles={$screenShareTiles} onCloseAll={closeAllScreenShares} />
{/if}

{#if $connection === 'connecting' || $connection === 'disconnected' || $connection === 'failed'}
  <ConnectionOverlay
    state={$connection}
    server={$selectedServer}
    {reconnecting}
    onRetry={retryConnect}
    onBack={() => leaveToServers()}
  />
{/if}

<style>
  /* App shell: three full-height panes separated by 1px borders. The
     sidebars sit on --color-bg, the chat pane on --color-surface. */
  .page {
    display: flex;
    height: 100vh;
    background: var(--color-bg);
    overflow: hidden;
  }

  .chat {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    position: relative;
    background: var(--color-surface);
    border-left: 1px solid var(--color-surface-outline);
    border-right: 1px solid var(--color-surface-outline);
  }

  /* pointer-events: none keeps drag events flowing to .chat underneath. */
  .drop-overlay {
    position: absolute;
    inset: 0;
    z-index: 30;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 2px dashed var(--color-primary);
    background: color-mix(in srgb, var(--color-surface) 80%, transparent);
    pointer-events: none;
  }

  .drop-overlay span {
    padding: var(--space-2) var(--space-4);
    border-radius: var(--radius-md);
    background: var(--color-surface-elevated);
    border: 1px solid var(--color-surface-outline);
    color: var(--color-on-surface);
    font-weight: 600;
    font-size: var(--text-md);
  }

  .messages-shell {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .messages {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    padding: var(--space-4) 0;
  }

  .day-separator {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: var(--space-4) var(--space-4) var(--space-2);
    color: var(--color-muted);
    font-size: var(--text-xs);
    font-weight: 600;
  }

  .day-separator::before,
  .day-separator::after {
    content: '';
    flex: 1;
    border-top: 1px solid var(--color-surface-outline);
  }

  .unread-divider {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: var(--space-2) var(--space-4);
    color: var(--color-error);
    font-size: var(--text-xs);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }

  .unread-divider::before,
  .unread-divider::after {
    content: '';
    flex: 1;
    border-top: 1px solid color-mix(in srgb, var(--color-error) 55%, transparent);
  }

  .channel-empty {
    margin: auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-6);
    text-align: center;
  }

  .channel-empty h3 {
    font-size: var(--text-xl);
  }

  .channel-empty p {
    margin: 0;
    color: var(--color-muted);
  }

  /* Responsive: stack panes on narrow windows. */
  @media (max-width: 900px) {
    .page {
      flex-direction: column;
      height: auto;
      min-height: 100vh;
      overflow: visible;
    }

    .page :global(.channels),
    .page :global(.sidebar) {
      width: 100% !important;
      max-height: 40vh;
      order: 0;
      border-bottom: 1px solid var(--color-surface-outline);
    }

    .chat {
      order: 1;
      border-left: none;
      border-right: none;
      min-height: 60vh;
    }

    .page :global(.sidebar) {
      order: 2;
      border-bottom: none;
      border-top: 1px solid var(--color-surface-outline);
    }
  }
</style>
