import { writable, get } from 'svelte/store';
import type { AttachmentInfo, Message, SearchResults } from '../types';
import { session } from './session';
import { notify } from '../notify';
import { channelNotifications } from './channelNotifications';
import { soundboardPrefs } from './soundboardSettings';
import { blockedUsers, isBlocked } from './blocks';
import { screenShareWindows } from './screenShareWindows';
import {
  prepareMessage,
  containsMention,
  normalizeReactions,
  normalizePollVotes,
  mergeHistory
} from '../message-utils';
import { parseWikiSearchHits, type SearchFilters } from '../chat/search';
import { parseGroupMentions, pingsMe, type GroupMentions } from '../chat/mentions';
import { mentionInbox, type InboxEntry } from './mentionInbox';
import { describeServerError } from '../errors';
import { WebSocketManager } from '../websocket-manager';
import { connection } from './connection';
import { typing } from './typing';
import { sendTypingIndicators } from './settings';
import { parseReadMarkers, unread } from './unread';
import { threadData } from './thread';
import { dm } from './dm';
import { drafts } from './drafts';
import { pinned } from './pins';
import { scheduled } from './scheduled';
import { peerKeys } from './peerKeys';
import { channelKeys } from './channelKeys';
import { decryptDm, decryptDmLayered, encryptDm, encryptDmLayered } from '../dm-crypto';
import { ownKemKeys, verifyPqKeys } from '../pq-keys';
import {
  decryptChannelMessage,
  encryptChannelMessage,
  parseSealedMessage,
  type ChannelMessagePayload,
  type SealedMessage
} from '../channel-crypto';
import { loadKeyPair } from '../keypair';
import { setUploadSession } from '../upload';
import { t } from '../i18n';

/** Maximum number of search results to request from server */
const MAX_SEARCH_RESULTS = 200;
/** Timeout for search requests in milliseconds */
const SEARCH_TIMEOUT_MS = 5000;
/** Timeout for peer key lookups in milliseconds */
const KEY_REQUEST_TIMEOUT_MS = 5000;
/** Minimum interval between typing events sent to the server */
const TYPING_SEND_INTERVAL_MS = 2000;
/**
 * Most messages the open channel holds once a live one arrives. Without a cap
 * a long session kept every message it ever scrolled past, in the store and
 * the DOM, and re-filtered and re-grouped all of them on every new message.
 * Trimming on a live message is invisible: the view jumps to the newest one
 * anyway, and scrolling back up reloads the trimmed pages from the server.
 * History pages themselves are never trimmed — that is the user reading back.
 * Above the 200 a jump to an old message loads, so that page survives a
 * message arriving right after it.
 */
const MAX_LIVE_MESSAGES = 300;

/** Refusal shown when sending into an encrypted channel without its key. */
const KEY_PENDING_MESSAGE = t('chatError.keyPending');

/** Pending search request tracking */
type PendingSearch = {
  resolve: (results: SearchResults) => void;
  reject: (error: Error) => void;
  timeout: ReturnType<typeof setTimeout>;
};

function createChatStore() {
  const { subscribe, update, set } = writable<Message[]>([]);
  const wsManager = new WebSocketManager();
  let requestIdCounter = 1;
  const pendingSearches = new Map<number, PendingSearch>();
  let lastTypingSentAt = 0;
  /** Channels whose messages are end-to-end encrypted, per the channel list. */
  let encryptedChannels = new Set<number>();
  /** The channel this connection is joined to; what `send` seals for. */
  let joinedChannelId = 0;
  /** Called with every live channel message once opened. A callback rather
   *  than an import because its one user, text-to-speech, needs the profiles
   *  store, and that store imports this one. */
  let liveListener: ((msg: Message) => void) | undefined;
  /** Last pin snapshot per channel, kept so sealed previews can be re-opened
   *  once the channel key arrives. */
  const rawPins = new Map<number, unknown[]>();
  /** Last scheduled-message snapshot, kept for the same reason as `rawPins`:
   *  a message written for an encrypted channel is sealed, and its preview can
   *  only be opened once that channel's key has arrived. */
  let rawScheduled: unknown[] = [];
  /** What to run once the server greets the connection with its challenge;
   *  the caller's `onOpen`, which signs it into the `presence` frame. */
  let onChallenge: ((challenge: string) => void) | undefined;

  /** Each peer's verified X-Wing key, from the same `user-key` answer; null
   *  when they published none, so DMs to them stay classical. */
  const peerKems = new Map<string, string | null>();

  /** In-flight and resolved peer key lookups, cached per connection. */
  const peerKeyRequests = new Map<string, Promise<string | null>>();
  const pendingKeyRequests = new Map<
    string,
    { resolve: (key: string | null) => void; timeout: ReturnType<typeof setTimeout> }
  >();

  /** Clear all pending search requests with an error */
  function clearPendingSearches(reason: string): void {
    for (const [id, entry] of pendingSearches.entries()) {
      clearTimeout(entry.timeout);
      entry.reject(new Error(reason));
      pendingSearches.delete(id);
    }
  }

  /** Drop peer key lookups from a previous connection. */
  function clearPeerKeyRequests(): void {
    for (const entry of pendingKeyRequests.values()) {
      clearTimeout(entry.timeout);
      entry.resolve(null);
    }
    pendingKeyRequests.clear();
    peerKeyRequests.clear();
    peerKems.clear();
  }

  /**
   * Resolve a peer's identity key for DM encryption: asks the server once
   * per connection and records the answer in the pinning store (which flags
   * key changes). Resolves to null when the peer has no key binding (e.g.
   * bots) or the server does not answer in time.
   */
  function fetchPeerKey(peer: string): Promise<string | null> {
    const cached = peerKeyRequests.get(peer);
    if (cached) return cached;
    const request = new Promise<string | null>((resolve) => {
      const timeout = setTimeout(() => {
        pendingKeyRequests.delete(peer);
        peerKeyRequests.delete(peer);
        resolve(null);
      }, KEY_REQUEST_TIMEOUT_MS);
      pendingKeyRequests.set(peer, { resolve, timeout });
      sendRaw({ type: 'get-user-key', user: peer });
    });
    peerKeyRequests.set(peer, request);
    return request;
  }

  /**
   * Decrypt a DM frame from a conversation with `peer`. NaCl box's shared
   * secret is symmetric, so the peer's public key decrypts both directions
   * (their messages and our own echoed/stored ones). Failures surface as a
   * `decryptFailed` placeholder message instead of being dropped.
   */
  async function decryptDmFrame(peer: string, msg: Message): Promise<Message> {
    const nonce = typeof msg.nonce === 'string' ? msg.nonce : null;
    const ciphertext = typeof msg.ciphertext === 'string' ? msg.ciphertext : null;
    let text: string | null = null;
    if (nonce && ciphertext) {
      const key = await fetchPeerKey(peer);
      const pair = loadKeyPair();
      if (key && msg.v === 2) {
        const sentByMe = msg.from === get(session).user;
        text = decryptDmLayered(nonce, ciphertext, key, pair, ownKemKeys(pair).secretKey, sentByMe);
      } else if (key) {
        text = decryptDm(nonce, ciphertext, key, pair.secretKey);
      }
    }
    if (text === null) {
      const failed: Message = { ...msg, decryptFailed: true };
      delete failed.text;
      return prepareMessage(failed);
    }
    return prepareMessage({ ...msg, text });
  }

  /**
   * Open a message from an encrypted channel and fold its payload back into
   * the shape the rest of the app renders (text, image, attachment, reply
   * quote). The sealed envelope is kept on the message so a later key can
   * re-open it; `decryptPending` marks exactly that case, and is what
   * separates "the key has not reached us yet" from `decryptFailed`, which is
   * final.
   *
   * A frame with no `enc` passes through untouched: plaintext channels, and
   * messages a channel carried before encryption was switched on, still
   * render normally.
   */
  function decryptChannelFrame(msg: Message): Message {
    const sealed = parseSealedMessage(msg.enc);
    if (!sealed) return prepareMessage(msg);
    const channelId = typeof msg.channelId === 'number' ? msg.channelId : joinedChannelId;
    const key = channelKeys.keyFor(channelId, sealed.epoch);
    const payload = key ? decryptChannelMessage(sealed, key) : null;
    if (!payload) {
      const failed: Message = { ...msg };
      delete failed.text;
      delete failed.image;
      delete failed.imageKey;
      delete failed.attachment;
      delete failed.spoiler;
      if (key) {
        failed.decryptFailed = true;
      } else {
        failed.decryptPending = true;
      }
      return prepareMessage(failed);
    }
    const opened: Message = { ...msg };
    delete opened.decryptFailed;
    delete opened.decryptPending;
    if (typeof payload.text === 'string') opened.text = payload.text;
    if (typeof payload.image === 'string') opened.image = payload.image;
    if (typeof payload.imageKey === 'string') opened.imageKey = payload.imageKey;
    if (payload.attachment) opened.attachment = payload.attachment;
    if (payload.spoiler === true) opened.spoiler = true;
    // The server cannot quote an encrypted message, so it sends the reply's id
    // and author with an empty snippet; the snippet travels sealed instead.
    if (opened.replyTo && typeof payload.replyText === 'string') {
      opened.replyTo = { ...opened.replyTo, text: payload.replyText };
    }
    return prepareMessage(opened);
  }

  /**
   * The text of a sealed channel envelope, or `null` when it cannot be opened
   * (key not arrived yet, or bad ciphertext).
   */
  function openSealedText(sealed: SealedMessage, channelId: number): string | null {
    const key = channelKeys.keyFor(channelId, sealed.epoch);
    const text = key ? decryptChannelMessage(sealed, key)?.text : null;
    return typeof text === 'string' ? text : null;
  }

  /**
   * Publish a channel's pins, opening any sealed previews on the way.
   *
   * Pins arrive with the channel join, which on a reconnect is before the
   * channel keys do, so the raw snapshot is kept and re-applied when a key
   * turns up — otherwise the pinned bar would sit empty until the next pin.
   */
  function applyPins(channelId: number, raw: unknown[]): void {
    rawPins.set(channelId, raw);
    pinned.setChannelPins(
      channelId,
      raw.map((item) => {
        if (!item || typeof item !== 'object') return item;
        const row = item as Record<string, unknown>;
        const sealed = parseSealedMessage(row.enc);
        return sealed ? { ...row, text: openSealedText(sealed, channelId) } : item;
      })
    );
  }

  /**
   * Hand the scheduled-message list to its store, opening the sealed preview
   * of anything written for an encrypted channel. A row whose key has not
   * arrived keeps a null `text` and renders as "encrypted" rather than as
   * something that failed.
   */
  function applyScheduled(raw: unknown[]): void {
    rawScheduled = raw;
    scheduled.setMessages(
      raw.map((item) => {
        if (!item || typeof item !== 'object') return item;
        const row = item as Record<string, unknown>;
        const sealed = parseSealedMessage(row.enc);
        if (!sealed) return item;
        const channelId = typeof row.channelId === 'number' ? row.channelId : joinedChannelId;
        return { ...row, text: openSealedText(sealed, channelId) };
      })
    );
  }

  /**
   * Re-open every message that was waiting on a key. Runs whenever the key
   * store changes, which is how a message that arrived before its epoch did
   * stops being a placeholder without the user reloading anything.
   */
  function retryPendingDecrypts(): void {
    update((messages) => {
      let changed = false;
      const next = messages.map((item) => {
        if (item.decryptPending !== true) return item;
        const opened = decryptChannelFrame(item);
        if (opened.decryptPending === true) return item;
        changed = true;
        return opened;
      });
      return changed ? next : messages;
    });
    for (const [channelId, raw] of rawPins) applyPins(channelId, raw);
    if (rawScheduled.length > 0) applyScheduled(rawScheduled);
    const thread = get(threadData);
    if (thread && thread.messages.some((item) => item.decryptPending === true)) {
      threadData.set({
        ...thread,
        messages: thread.messages.map((item) =>
          item.decryptPending === true ? decryptChannelFrame(item) : item
        )
      });
    }
  }

  /** Build the sealed envelope for a message in the joined channel, if it is
   *  encrypted. Returns `null` when the channel is plaintext (send as-is) and
   *  `'locked'` when it is encrypted but we hold no key to send under. */
  function sealForJoinedChannel(payload: ChannelMessagePayload): Record<string, unknown> | null | 'locked' {
    if (!encryptedChannels.has(joinedChannelId)) return null;
    const current = channelKeys.currentKey(joinedChannelId);
    if (!current) return 'locked';
    const sealed = encryptChannelMessage(payload, current.epoch, current.key);
    return sealed ? { epoch: sealed.epoch, nonce: sealed.nonce, ciphertext: sealed.ciphertext } : 'locked';
  }

  /* The signed-in user's role ids, for group mentions. Supplied by
     `stores/roles.ts`, which imports this module and so cannot be imported
     by it; until then nobody holds a role and only `@here` pings. */
  let ownRoleIds: () => number[] = () => [];

  function setOwnRoleIds(lookup: () => number[]): void {
    ownRoleIds = lookup;
  }

  /**
   * Whether a message pings the signed-in user: by name, or through a group
   * the server authorized. Never through the text of a group mention — anyone
   * may type `@here`, only the `mentions` field is checked.
   *
   * `findable` is whether the server's mentions inbox could list it again:
   * it reads plaintext names and role pings, never a sealed text or `@here`.
   */
  function mentionOf(
    text: string | undefined,
    mentions: unknown,
    current: string,
    sealed: boolean
  ): { mention: boolean; findable: boolean } {
    const groups = parseGroupMentions(mentions);
    const roles = ownRoleIds();
    const byRole = !!groups && groups.roles.some((id) => roles.includes(id));
    const byName = containsMention(text, current);
    return { mention: byName || pingsMe(groups, roles), findable: byRole || (byName && !sealed) };
  }

  /** A message as a mentions-inbox entry, or null when it lacks the ids. */
  function inboxEntry(msg: Message, liveOnly = false): InboxEntry | null {
    if (typeof msg.id !== 'number' || typeof msg.channelId !== 'number') return null;
    if (typeof msg.user !== 'string') return null;
    return {
      id: msg.id,
      channelId: msg.channelId,
      user: msg.user,
      text: typeof msg.text === 'string' && msg.text.trim() !== '' ? msg.text : null,
      timestamp: typeof msg.timestamp === 'string' ? msg.timestamp : null,
      liveOnly
    };
  }

  /**
   * Raise a desktop notification for a channel message, if the channel's
   * notification preference asks for one.
   */
  function notifyChannelMessage(
    channelId: number,
    sender: string | undefined,
    text: string,
    mention: boolean
  ): void {
    if (isBlocked(sender)) return;
    const preference = get(channelNotifications)[channelId] ?? 'all';
    if (preference === 'mentions' ? !mention : preference !== 'all') return;
    const from = sender ?? t('notification.unknownUser');
    const body = text.trim();
    if (mention) {
      notify(t('notification.mention', { name: from }), body || t('notification.mentionedYou', { name: from }));
    } else {
      notify(t('notification.message'), t('notification.messageBody', { name: from, text: body || t('notification.sentMessage') }));
    }
  }

  /** Handle incoming messages from WebSocket */
  function handleMessage(msg: Message): void {
    const current = get(session).user;

    switch (msg.type) {
      // The server's first frame on every connection. The challenge is both
      // what `presence` signs and, once that succeeds, the session `/upload`
      // accepts; see docs/security.md.
      case 'auth-challenge': {
        if (typeof msg.challenge !== 'string' || !msg.challenge) break;
        setUploadSession(msg.challenge);
        const run = onChallenge;
        onChallenge = undefined;
        run?.(msg.challenge);
        break;
      }

      case 'chat': {
        const prepared = decryptChannelFrame(msg);
        update((m) => [...m, prepared].slice(-MAX_LIVE_MESSAGES));
        liveListener?.(prepared);

        // The author's message arriving supersedes their typing signal.
        if (typeof prepared.channelId === 'number' && prepared.user) {
          typing.clear(prepared.channelId, prepared.user);
        }

        if (!current || prepared.user !== current) {
          const { mention, findable } = current
            ? mentionOf(prepared.text, prepared.mentions, current, parseSealedMessage(msg.enc) !== null)
            : { mention: false, findable: false };
          notifyChannelMessage(prepared.channelId ?? 0, prepared.user, prepared.text ?? '', mention);
          // In the open channel, so read as it lands: listed, not counted.
          const entry = mention && !isBlocked(prepared.user) ? inboxEntry(prepared, !findable) : null;
          if (entry) mentionInbox.add(entry, false);
        }
        break;
      }

      case 'history': {
        const msgs = ((msg.messages as Message[]) || []).map((item) => decryptChannelFrame(item));
        update((m) => mergeHistory(m, msgs));
        break;
      }

      // Sent at sign-in, ahead of the channel list, so a channel's marker is
      // in place by the time the page opens it and draws the divider.
      case 'read-markers': {
        const markers = parseReadMarkers(msg);
        unread.load(markers.channels);
        dm.loadReadState(
          Object.fromEntries(Object.entries(markers.dms).filter(([peer]) => !isBlocked(peer)))
        );
        break;
      }

      // Another client of this account read further; catch up so its
      // badges clear here too.
      case 'read-marker': {
        const messageId = msg.messageId;
        if (typeof messageId !== 'number' || !Number.isSafeInteger(messageId)) break;
        if (typeof msg.channelId === 'number') unread.markRead(msg.channelId, messageId);
        else if (typeof msg.with === 'string') dm.markRead(msg.with, messageId);
        break;
      }

      case 'resync': {
        // The connection fell behind the server-wide broadcast and lost
        // frames. The server has re-sent every snapshot it can; a DM
        // conversation is the one thing only this client knows is open.
        const peer = dm.getActive();
        if (peer) loadDmHistory(peer);
        break;
      }

      case 'reaction-update': {
        const messageId = msg.messageId as number | undefined;
        if (typeof messageId === 'number') {
          const reactions = normalizeReactions(msg.reactions ?? {});
          update((messages) =>
            messages.map((m) => (m.id === messageId ? { ...m, reactions } : m))
          );
        }
        break;
      }

      case 'poll-update': {
        const messageId = msg.messageId;
        if (typeof messageId !== 'number') break;
        update((messages) =>
          messages.map((m) =>
            m.id === messageId && m.poll
              ? { ...m, poll: { ...m.poll, votes: normalizePollVotes(msg.votes, m.poll.options.length) } }
              : m
          )
        );
        break;
      }

      case 'message-edited': {
        const messageId = msg.id as number | undefined;
        if (typeof messageId !== 'number') break;
        const editedAt = typeof msg.editedAt === 'string' ? msg.editedAt : undefined;
        const sealed = parseSealedMessage(msg.enc);
        if (sealed) {
          // The edit replaces the sealed payload; re-open it through the same
          // path a fresh message takes, so a missing key leaves a placeholder
          // rather than the pre-edit text.
          update((messages) =>
            messages.map((m) =>
              m.id === messageId
                ? decryptChannelFrame({ ...m, enc: msg.enc, edited: true, editedAt })
                : m
            )
          );
        } else if (typeof msg.text === 'string') {
          const text = msg.text;
          update((messages) =>
            messages.map((m) => (m.id === messageId ? { ...m, text, edited: true, editedAt } : m))
          );
        }
        break;
      }

      case 'messages-purged': {
        // An Owner wiped the server's history from the Danger Zone. Every
        // message the client is holding is gone server-side, including the
        // pins, threads and mentions that point at them, so the local copies
        // have to go too — otherwise the channel keeps rendering messages
        // nobody can load, react to or open again.
        set([]);
        threadData.set(null);
        pinned.reset();
        unread.reset();
        mentionInbox.reset();
        break;
      }

      case 'message-deleted': {
        const messageId = (msg.id as number | undefined) ?? (msg.messageId as number | undefined);
        if (typeof messageId === 'number') {
          update((messages) => messages.filter((m) => m.id !== messageId));
          mentionInbox.remove(messageId);
        }
        break;
      }

      // The answer to `load-mentions`. Opened here, where the channel keys
      // are, so role pings in an encrypted channel list readable text when
      // this client holds the key.
      case 'mentions-inbox': {
        const list = Array.isArray(msg.messages) ? (msg.messages as Message[]) : [];
        const entries = list
          .filter((item): item is Message => !!item && typeof item === 'object')
          .map((item) => inboxEntry(decryptChannelFrame(item)))
          .filter((entry): entry is InboxEntry => entry !== null);
        mentionInbox.load(entries);
        break;
      }

      case 'search-results': {
        const requestId = Number(msg.requestId);
        if (!Number.isNaN(requestId)) {
          const pending = pendingSearches.get(requestId);
          if (pending) {
            pendingSearches.delete(requestId);
            clearTimeout(pending.timeout);
            const list: Message[] = Array.isArray(msg.messages)
              ? (msg.messages as Message[])
              : [];
            const prepared = list.map((item) => decryptChannelFrame(item));
            // Wiki pages ride the same frame: one query, two indexes.
            pending.resolve({ messages: prepared, pages: parseWikiSearchHits(msg.pages) });
          }
        }
        break;
      }

      case 'typing': {
        const channelId = msg.channelId as number | undefined;
        const user = msg.user as string | undefined;
        if (typeof channelId === 'number' && typeof user === 'string' && user !== current) {
          typing.bump(channelId, user);
        }
        break;
      }

      case 'pins': {
        const channelId = msg.channelId as number | undefined;
        if (typeof channelId === 'number') {
          applyPins(channelId, Array.isArray(msg.pins) ? (msg.pins as unknown[]) : []);
        }
        break;
      }

      case 'scheduled-messages': {
        applyScheduled(Array.isArray(msg.items) ? (msg.items as unknown[]) : []);
        break;
      }

      case 'reminders': {
        scheduled.setReminders(Array.isArray(msg.items) ? (msg.items as unknown[]) : []);
        break;
      }

      case 'reminder-due': {
        // The live announcement, which only reaches a client that is connected
        // when it fires. It exists for the notification alone: the list is
        // refreshed by the snapshot that follows it, and anybody who was
        // offline finds the reminder already marked due at their next
        // `presence`.
        if (typeof msg.text === 'string' && msg.text) void notify(t('notification.reminder'), msg.text);
        break;
      }

      // The channel list is where encryption status arrives, so it is also
      // where key fetching starts and stops.
      case 'channel-list': {
        const list = Array.isArray(msg.channels) ? (msg.channels as unknown[]) : [];
        encryptedChannels = new Set(
          list
            .filter(
              (item): item is Record<string, unknown> =>
                !!item && typeof item === 'object' && (item as Record<string, unknown>).e2ee === true
            )
            .map((item) => item.id)
            .filter((id): id is number => typeof id === 'number')
        );
        channelKeys.syncChannels([...encryptedChannels]);
        break;
      }

      case 'channel-keys': {
        channelKeys.receive(msg as Record<string, unknown>);
        retryPendingDecrypts();
        break;
      }

      // A member handed out or rotated a key. Re-read rather than trusting the
      // notification's contents: wraps are per-recipient and only ours are
      // ours to fetch.
      case 'channel-keys-changed': {
        const channelId = msg.channelId as number | undefined;
        if (typeof channelId === 'number') channelKeys.request(channelId);
        break;
      }

      case 'dm': {
        const from = typeof msg.from === 'string' ? msg.from : null;
        const to = typeof msg.to === 'string' ? msg.to : null;
        if (!from || !to || !current) break;
        // Dropped on arrival: the server still delivers, since a block is
        // never sent to it.
        if (from !== current && isBlocked(from)) break;
        const peer = from === current ? to : from;
        void decryptDmFrame(peer, msg).then((prepared) => {
          dm.receive(prepared, current);
          if (dm.getActive() === peer) markDmRead(peer);
          if (from !== current && dm.getActive() !== from) {
            const text = (prepared.text ?? '').trim();
            notify(t('notification.dm', { name: from }), text || t('notification.sentYouMessage'));
          }
        });
        break;
      }

      // The sender edited or deleted a DM; the server routes both only to
      // the two participants, as it does the DM itself.
      case 'dm-edited':
      case 'dm-deleted': {
        const id = typeof msg.id === 'number' ? msg.id : null;
        const from = typeof msg.from === 'string' ? msg.from : null;
        const to = typeof msg.to === 'string' ? msg.to : null;
        if (id === null || !from || !to || !current) break;
        const peer = from === current ? to : from;
        if (msg.type === 'dm-deleted') {
          dm.remove(peer, id);
          break;
        }
        const held = dm.find(peer, id);
        // An edit to a message not loaded yet arrives with the history.
        if (!held) break;
        const { decryptFailed: _stale, ...rest } = held;
        const editedAt = typeof msg.editedAt === 'string' ? msg.editedAt : undefined;
        void decryptDmFrame(peer, {
          ...rest,
          nonce: msg.nonce,
          ciphertext: msg.ciphertext,
          // An edit may be layered where the original was not, or back.
          v: msg.v,
          edited: true,
          editedAt
        }).then((prepared) => dm.setHistory(peer, [prepared]));
        break;
      }

      case 'dm-history': {
        const peer = typeof msg.with === 'string' ? msg.with : null;
        if (peer) {
          const list: Message[] = (Array.isArray(msg.messages) ? (msg.messages as Message[]) : [])
            .filter((item) => !isBlocked(peer) || item.from === current);
          void Promise.all(list.map((item) => decryptDmFrame(peer, item))).then((prepared) => {
            dm.setHistory(peer, prepared);
            if (dm.getActive() === peer) markDmRead(peer);
          });
        }
        break;
      }

      case 'user-key': {
        const user = typeof msg.user === 'string' ? msg.user : null;
        if (!user) break;
        const pending = pendingKeyRequests.get(user);
        if (!pending) break;
        pendingKeyRequests.delete(user);
        clearTimeout(pending.timeout);
        const key = typeof msg.publicKey === 'string' ? msg.publicKey : null;
        if (key) {
          peerKeys.observe(user, key);
          peerKems.set(user, verifyPqKeys(msg.pqKeys, key)?.kem ?? null);
        } else {
          // No binding yet (e.g. a bot, or a user who never connected):
          // don't cache the miss so a later attempt asks again.
          peerKeyRequests.delete(user);
        }
        pending.resolve(key);
        break;
      }

      case 'thread': {
        const rootId = msg.rootId as number | undefined;
        const channelId = msg.channelId as number | undefined;
        if (typeof rootId === 'number' && typeof channelId === 'number') {
          const list: Message[] = Array.isArray(msg.messages) ? (msg.messages as Message[]) : [];
          threadData.set({
            rootId,
            channelId,
            messages: list.map((item) => decryptChannelFrame(item))
          });
        }
        break;
      }

      // Global announcement for messages in every channel; the full message
      // only reaches clients joined to its channel, so unread tracking and
      // cross-channel notifications hang off this event instead.
      case 'message-notify': {
        const channelId = msg.channelId as number | undefined;
        const messageId = msg.id as number | undefined;
        const sender = typeof msg.user === 'string' ? msg.user : undefined;
        if (typeof channelId !== 'number' || typeof messageId !== 'number') break;
        if (current && sender === current) break;
        // Messages for the channel on screen arrive as regular chat events,
        // which already handle notifications there.
        if (channelId === unread.getActive()) break;

        // In an encrypted channel the announcement carries the sealed
        // envelope instead of the text; members hold the key, so mention
        // detection and notification previews keep working locally.
        const sealed = parseSealedMessage(msg.enc);
        const text = sealed
          ? (openSealedText(sealed, channelId) ?? '')
          : typeof msg.text === 'string'
            ? msg.text
            : '';
        const { mention, findable } = current
          ? mentionOf(text, msg.mentions, current, sealed !== null)
          : { mention: false, findable: false };
        unread.recordIncoming(channelId, messageId, mention);
        if (mention && sender && !isBlocked(sender)) {
          mentionInbox.add(
            {
              id: messageId,
              channelId,
              user: sender,
              text: text.trim() !== '' ? text : null,
              timestamp: new Date().toISOString(),
              liveOnly: !findable
            },
            true
          );
        }

        notifyChannelMessage(channelId, sender, text, mention);
        break;
      }

      case 'search-error': {
        const requestId = Number(msg.requestId);
        if (!Number.isNaN(requestId)) {
          const pending = pendingSearches.get(requestId);
          if (pending) {
            pendingSearches.delete(requestId);
            clearTimeout(pending.timeout);
            const errorMessage =
              typeof msg.message === 'string' ? msg.message : t('chatError.searchFailed');
            pending.reject(new Error(errorMessage));
          }
        }
        break;
      }
    }
  }

  /**
   * Drop everything held for the current server. Shared by connect (to a
   * new server) and disconnect so the two lists cannot drift apart.
   */
  function resetSession(): void {
    set([]);
    setUploadSession(null);
    typing.reset();
    unread.reset();
    threadData.set(null);
    dm.reset();
    pinned.reset();
    // Channel keys are held in memory only — the server keeps the wraps, and
    // they are re-fetched from the channel list the next connection sends.
    channelKeys.reset();
    encryptedChannels = new Set();
    joinedChannelId = 0;
    rawPins.clear();
    rawScheduled = [];
    scheduled.reset();
    mentionInbox.reset();
    clearPeerKeyRequests();
  }

  /** Connect to a WebSocket server. */
  function connect(url: string, onOpen?: (challenge: string) => void): void {
    resetSession();
    onChallenge = onOpen;
    // Per-channel notification preferences are persisted per server; switch
    // the store to this server's slice. Read markers come from the server.
    channelNotifications.setServer(url);
    // Sound ids and usernames are also only unique per server.
    soundboardPrefs.setServer(url);
    blockedUsers.setServer(url);
    // Screen share windows are remembered per sharer, which is a username too.
    screenShareWindows.setServer(url);
    // Key pins persist per server; in-flight lookups belong to the old one.
    peerKeys.setServer(url);
    // Unsent composer text is parked per server too, so a reconnect gives
    // back what was half-typed instead of discarding it.
    drafts.setServer(url);
    connection.set('connecting');
    wsManager.connect(
      url,
      handleMessage,
      () => {
        connection.set('connected');
      },
      (info) => {
        clearPendingSearches(t('chatError.connectionClosed'));
        clearPeerKeyRequests();
        // Intentional closes (leaving the server, reconnecting) update the
        // state themselves; everything else is a failure to surface.
        if (!info.intentional) {
          connection.set(info.opened ? 'disconnected' : 'failed');
        }
      },
      () => clearPendingSearches(t('chatError.connectionError'))
    );
    // connect() is a no-op when already connected to the same URL; reflect that.
    if (wsManager.isConnected()) {
      connection.set('connected');
    }
  }

  /**
   * Mark the connection as lost when the server stops responding even though
   * the socket still looks open (e.g. network dropped without a close frame).
   */
  function connectionLost(): void {
    if (!wsManager.isConnected()) return;
    wsManager.disconnect();
    clearPendingSearches(t('chatError.connectionLost'));
    clearPeerKeyRequests();
    connection.set('disconnected');
  }

  /**
   * Send a chat message, sealing it first when the joined channel is
   * end-to-end encrypted.
   *
   * `content` is everything that must stay off the server in an encrypted
   * channel (text, an image URL, an attachment); `extra` is the metadata that
   * has to stay readable for the server to route and thread the message.
   * Returns an error string for the caller to surface, or null on success.
   */
  function sendMessage(
    user: string,
    content: ChannelMessagePayload,
    extra: Record<string, unknown> = {}
  ): string | null {
    if (!wsManager.isConnected()) return t('chatError.notConnected');

    // No timestamp: the server stamps every message with its own time.
    const payload: Record<string, unknown> = {
      type: 'chat',
      user,
      ...extra
    };

    const sealed = sealForJoinedChannel(content);
    if (sealed === 'locked') {
      return KEY_PENDING_MESSAGE;
    }
    if (sealed) {
      payload.enc = sealed;
    } else {
      Object.assign(payload, content);
      delete payload.replyText;
    }
    wsManager.send(payload);
    return null;
  }

  /**
   * Send a chat message.
   * @param replyText - Quoted snippet, needed only in encrypted channels where
   *   the server has no plaintext to quote from
   * @param mentions - Groups the message pings (`groupMentionsIn`); the server
   *   refuses the whole message if the sender may not ping groups
   * @returns null on success, or an error message for the caller to surface
   */
  function send(
    user: string,
    text: string,
    replyTo?: number,
    replyText?: string,
    mentions?: GroupMentions | null
  ): string | null {
    const extra: Record<string, unknown> = {};
    if (typeof replyTo === 'number' && Number.isFinite(replyTo)) {
      extra.replyTo = replyTo;
    }
    // Plaintext beside a sealed message on purpose: the server has to see
    // which groups are pinged to authorize it, and learns nothing else.
    if (mentions) extra.mentions = mentions;
    return sendMessage(user, { text, replyText }, extra);
  }

  /** Send a `/tts` message: the text, flagged for listeners to hear it read
   *  aloud. The flag stays plaintext beside a sealed message, like the reply
   *  id; it says how to deliver the words, not what they are. */
  function sendTts(user: string, text: string): string | null {
    return sendMessage(user, { text }, { tts: true });
  }

  /**
   * Send an uploaded image or file. In an encrypted channel the bytes on the
   * server are sealed (`uploadAttachment` with `seal`), and the reference and
   * the key that opens them travel inside the sealed message.
   * @returns null on success, or an error message for the caller to surface
   */
  function sendUpload(
    user: string,
    content: {
      image?: string;
      imageKey?: string;
      attachment?: AttachmentInfo;
      spoiler?: boolean;
    }
  ): string | null {
    return sendMessage(user, content);
  }

  /**
   * Forward an existing message into another channel.
   *
   * Only the two ids travel. The server copies the words out of the message it
   * stored and stamps the attribution itself, so a forward cannot claim
   * somebody said something they did not — see
   * `murmer_server/src/ws/handlers/messages.rs`.
   *
   * Forwarding into a DM is not this: that copy is composed and sealed by the
   * client, because the server can read neither end of it. See
   * `src/lib/chat/forward.ts`.
   * @returns null on success, or an error message for the caller to surface
   */
  function forward(messageId: number, channelId: number): string | null {
    if (!wsManager.isConnected()) return t('chatError.notConnected');
    wsManager.send({ type: 'forward-message', messageId, channelId });
    return null;
  }

  /**
   * Switch the connection to a channel.
   * @param announce - False records the channel the server already placed us
   *   in (the default channel right after presence) without a redundant join.
   */
  function join(channelId: number, announce = true): void {
    joinedChannelId = channelId;
    if (announce) sendRaw({ type: 'join', channelId });
  }

  /**
   * Signal that the user is typing in the current channel. Throttled so
   * keystrokes don't turn into a message flood.
   */
  function sendTyping(): void {
    if (!wsManager.isConnected() || !get(sendTypingIndicators)) return;
    const now = Date.now();
    if (now - lastTypingSentAt < TYPING_SEND_INTERVAL_MS) return;
    lastTypingSentAt = now;
    wsManager.send({ type: 'typing' });
  }

  /** Seal a DM layered when the peer published post-quantum keys, else
   *  classically; see dm-crypto.ts. */
  function sealDm(peer: string, key: string, text: string) {
    const pair = loadKeyPair();
    const kem = peerKems.get(peer);
    return kem
      ? encryptDmLayered(text, key, kem, pair, ownKemKeys(pair).publicKey)
      : encryptDm(text, key, pair.secretKey);
  }

  /**
   * Encrypt and send a direct message to another user.
   * @returns null on success, or an error message for the caller to surface
   */
  async function sendDm(to: string, text: string): Promise<string | null> {
    if (!wsManager.isConnected()) return t('chatError.notConnected');
    const key = await fetchPeerKey(to);
    if (!key) {
      return t('chatError.noPeerKey', { name: to });
    }
    if (peerKeys.hasConflict(to)) {
      return t('chatError.peerKeyChanged', { name: to });
    }
    const payload = sealDm(to, key, text);
    if (!payload) return t('chatError.encryptFailed');
    wsManager.send({ type: 'dm', to, ...payload });
    return null;
  }

  /**
   * Re-encrypt and send an edit of one of our own DMs.
   * @returns null on success, or an error message for the caller to surface
   */
  async function editDm(peer: string, id: number, text: string): Promise<string | null> {
    if (!wsManager.isConnected()) return t('chatError.notConnected');
    const key = await fetchPeerKey(peer);
    if (!key) return t('chatError.noPeerKey', { name: peer });
    if (peerKeys.hasConflict(peer)) return t('chatError.peerKeyChanged', { name: peer });
    const payload = sealDm(peer, key, text);
    if (!payload) return t('chatError.encryptFailed');
    wsManager.send({ type: 'edit-dm', id, ...payload });
    return null;
  }

  /** Delete one of our own DMs for both sides. */
  function deleteDm(id: number): void {
    sendRaw({ type: 'delete-dm', id });
  }

  /** Load the direct message history with another user. */
  function loadDmHistory(peer: string, before?: number): void {
    sendRaw({ type: 'load-dm-history', with: peer, before });
  }

  /** Load all messages belonging to a thread. */
  function loadThread(rootId: number): void {
    if (typeof rootId !== 'number' || Number.isNaN(rootId)) return;
    sendRaw({ type: 'load-thread', rootId });
  }

  /**
   * Post a poll: the question is the message text, the options ride beside
   * it. The server refuses one in an encrypted channel, where it could not
   * count the votes without seeing them.
   * @returns null on success, or an error message for the caller to surface
   */
  function sendPoll(user: string, question: string, options: string[]): string | null {
    return sendMessage(user, { text: question }, { poll: { options } });
  }

  /** Vote for option `option` of a poll, or take the vote back with null. */
  function votePoll(messageId: number, option: number | null): void {
    if (!wsManager.isConnected()) return;
    wsManager.send({ type: 'poll-vote', messageId, option });
  }

  /** Send a self-destructing chat message; `expiresAt` is ISO 8601. */
  function sendEphemeral(user: string, text: string, expiresAt: string): string | null {
    return sendMessage(user, { text }, { ephemeral: true, expiresAt });
  }

  /**
   * Queue a message to be posted into the joined channel later.
   *
   * Sealed here, not at delivery: the server never holds the key to an
   * encrypted channel, so a message written for one has to leave this client
   * already sealed and sit in the queue that way. It is sealed under the epoch
   * that is current *now*, which is the same epoch a message sent now would
   * use — a member removed before it goes out still cannot read it, and one
   * added after can read it exactly as they can read every other message from
   * that epoch.
   * @returns null on success, or an error message for the caller to surface
   */
  function scheduleMessage(
    channelId: number,
    text: string,
    scheduledFor: string
  ): string | null {
    if (!wsManager.isConnected()) return t('chatError.notConnected');
    const payload: Record<string, unknown> = {
      type: 'schedule-message',
      channelId,
      scheduledFor
    };
    const sealed = sealForJoinedChannel({ text });
    if (sealed === 'locked') {
      return KEY_PENDING_MESSAGE;
    }
    if (sealed) {
      payload.enc = sealed;
    } else {
      payload.text = text;
    }
    wsManager.send(payload);
    return null;
  }

  /** Cancel one of this account's scheduled messages. */
  function cancelScheduledMessage(id: number): void {
    sendRaw({ type: 'cancel-scheduled-message', id });
  }

  /**
   * Set a private reminder, optionally anchored to a message.
   *
   * Only the message id travels: the server resolves the channel from the row
   * it stored, so a reminder cannot claim to point into a channel its owner
   * cannot see.
   */
  function setReminder(text: string, remindAt: string, messageId?: number): void {
    sendRaw({ type: 'set-reminder', text, remindAt, messageId });
  }

  /** Dismiss a reminder, due or not. */
  function cancelReminder(id: number): void {
    sendRaw({ type: 'cancel-reminder', id });
  }

  /** Ask the server for the mentions inbox; answered by `mentions-inbox`. */
  function loadMentions(): void {
    if (!wsManager.isConnected()) return;
    mentionInbox.setLoading(true);
    sendRaw({ type: 'load-mentions' });
  }

  /** Re-ask for both queues; the panel does this when it opens. */
  function refreshScheduled(): void {
    sendRaw({ type: 'get-reminders' });
    sendRaw({ type: 'get-scheduled-messages' });
  }

  /** Send a raw message object. */
  function sendRaw(data: unknown): void {
    wsManager.send(data);
  }

  /** Record that everything up to `messageId` in a channel has been seen,
   *  telling the server only when that moves the marker. */
  function markRead(channelId: number, messageId: number): void {
    if (unread.markRead(channelId, messageId)) {
      sendRaw({ type: 'mark-read', channelId, messageId });
    }
  }

  /** Record that the conversation with `peer` has been read as far as this
   *  client holds it. */
  function markDmRead(peer: string): void {
    const messageId = dm.latestId(peer);
    if (messageId !== null && dm.markRead(peer, messageId)) {
      sendRaw({ type: 'mark-read', with: peer, messageId });
    }
  }

  /** Load message history for a channel. */
  function loadHistory(channelId: number, before?: number, limit = 50): void {
    sendRaw({ type: 'load-history', channelId, before, limit });
  }

  /** React to a message with an emoji. */
  function react(messageId: number, emoji: string, action: 'add' | 'remove'): void {
    if (!wsManager.isConnected()) return;
    if (typeof messageId !== 'number' || Number.isNaN(messageId)) return;

    const trimmed = emoji.trim();
    if (!trimmed) return;

    const payload = { type: 'react', messageId, emoji: trimmed, action };
    wsManager.send(payload);
  }

  /**
   * Search a channel: its message history and its wiki pages, which the
   * server answers on one frame from two full-text indexes.
   */
  function search(
    channelId: number,
    query: string,
    limit = 50,
    filters: SearchFilters = {}
  ): Promise<SearchResults> {
    if (!wsManager.isConnected()) {
      return Promise.reject(new Error(t('chatError.notConnected')));
    }

    const trimmedQuery = query.trim();
    if (!trimmedQuery && Object.keys(filters).length === 0) {
      return Promise.resolve({ messages: [], pages: [] });
    }

    const boundedLimit = Math.min(Math.max(Math.floor(limit), 1), MAX_SEARCH_RESULTS);
    const requestId = requestIdCounter++;

    return new Promise<SearchResults>((resolve, reject) => {
      const timeout = setTimeout(() => {
        if (pendingSearches.delete(requestId)) {
          reject(new Error(t('chatError.searchTimedOut')));
        }
      }, SEARCH_TIMEOUT_MS);

      pendingSearches.set(requestId, { resolve, reject, timeout });

      const payload = {
        type: 'search-history',
        channelId,
        query: trimmedQuery,
        filters,
        limit: boundedLimit,
        requestId
      };
      wsManager.send(payload);
    });
  }

  /** Edit a previously sent message. */
  function edit(messageId: number, text: string): string | null {
    if (!wsManager.isConnected()) return t('chatError.notConnected');
    if (typeof messageId !== 'number' || Number.isNaN(messageId)) return null;

    const trimmed = text.trim();
    if (!trimmed) return null;

    const sealed = sealForJoinedChannel({ text });
    if (sealed === 'locked') {
      return KEY_PENDING_MESSAGE;
    }
    wsManager.send(
      sealed ? { type: 'edit-message', messageId, enc: sealed } : { type: 'edit-message', messageId, text }
    );
    return null;
  }

  /** @param files - Upload keys the sealed message carries (`sealedUploadKeys`); the server frees only the author's own. */
  function deleteMessage(messageId: number, files: string[] = []): void {
    if (!wsManager.isConnected()) return;
    if (typeof messageId !== 'number' || Number.isNaN(messageId)) return;

    wsManager.send({ type: 'delete-message', messageId, files });
  }

  /** Disconnect from the WebSocket server. */
  function disconnect(): void {
    wsManager.disconnect();
    resetSession();
    clearPendingSearches(t('chatError.disconnected'));
    connection.set('idle');
  }

  function on(type: string, callback: (msg: Message) => void): void {
    wsManager.on(type, callback);
  }

  function off(type: string, callback: (msg: Message) => void): void {
    wsManager.off(type, callback);
  }

  // The key store talks to the server through this connection; it deliberately
  // does not import the chat store back, so the dependency runs one way.
  channelKeys.setTransport(sendRaw);

  return {
    subscribe,
    setOwnRoleIds,
    connect,
    connectionLost,
    join,
    send,
    sendTts,
    sendUpload,
    forward,
    sendDm,
    editDm,
    deleteDm,
    sendEphemeral,
    sendPoll,
    votePoll,
    scheduleMessage,
    cancelScheduledMessage,
    setReminder,
    cancelReminder,
    refreshScheduled,
    loadMentions,
    sendTyping,
    sendRaw,
    loadHistory,
    loadDmHistory,
    markRead,
    markDmRead,
    loadThread,
    react,
    search,
    edit,
    delete: deleteMessage,
    on,
    off,
    onLiveMessage: (listener: (msg: Message) => void) => {
      liveListener = listener;
    },
    disconnect,
    clear: () => set([])
  };
}

export const chat = createChatStore();

/**
 * Hand `onError` the readable text of every server error whose code is in
 * `codes`, until the returned function is called. Shaped for `onMount`, which
 * runs a returned function on destroy.
 */
export function onServerError(
  codes: ReadonlySet<string>,
  onError: (text: string) => void
): () => void {
  const handler = (msg: Message) => {
    const code = msg.message;
    if (typeof code === 'string' && codes.has(code)) onError(describeServerError(code));
  };
  chat.on('error', handler);
  return () => chat.off('error', handler);
}
