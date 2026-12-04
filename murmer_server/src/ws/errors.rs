//! WebSocket error message constants.
//!
//! Pre-serialized `{"type":"error","message":"<code>"}` frames, sent to a
//! single client via [`crate::ws::helpers::send_error`]. The client maps each
//! code to user-facing text in `murmer_client/src/lib/errors.ts`;
//! `server-mirror.test.ts` fails when a code here has no text there.

/// Client attempted to send a message without authenticating first.
pub const UNAUTHENTICATED: &str = r#"{"type":"error","message":"unauthenticated"}"#;

/// The provided server password did not match.
pub const INVALID_PASSWORD: &str = r#"{"type":"error","message":"invalid-password"}"#;

/// The presented invite code is unknown, expired or out of uses. One code
/// covers all three on purpose: telling them apart would let anyone holding a
/// guess find out whether it named a real invite.
pub const INVALID_INVITE: &str = r#"{"type":"error","message":"invalid-invite"}"#;

pub const AUTH_RATE_LIMIT: &str = r#"{"type":"error","message":"auth-rate-limit"}"#;

pub const INVALID_SIGNATURE: &str = r#"{"type":"error","message":"invalid-signature"}"#;

/// The account has post-quantum keys bound, and the presence did not carry
/// a valid ML-DSA signature over the challenge: an outdated client, or an
/// Ed25519 key in somebody else's hands.
pub const INVALID_PQ_SIGNATURE: &str = r#"{"type":"error","message":"invalid-pq-signature"}"#;

pub const INVALID_SIGNATURE_FORMAT: &str =
    r#"{"type":"error","message":"invalid-signature-format"}"#;

pub const INVALID_PUBLIC_KEY: &str = r#"{"type":"error","message":"invalid-public-key"}"#;

pub const INVALID_KEY_LENGTH: &str = r#"{"type":"error","message":"invalid-key-length"}"#;

/// Base64 encoding is invalid.
pub const INVALID_ENCODING: &str = r#"{"type":"error","message":"invalid-encoding"}"#;

pub const INVALID_USERNAME: &str = r#"{"type":"error","message":"invalid-username"}"#;

/// The name is already bound to a different public key on this server.
pub const USERNAME_TAKEN: &str = r#"{"type":"error","message":"username-taken"}"#;

/// A check presence depends on (name binding, ban list) could not be read.
/// The connection is refused rather than admitted unchecked.
pub const LOGIN_FAILED: &str = r#"{"type":"error","message":"login-failed"}"#;

pub const INVALID_CHANNEL_NAME: &str = r#"{"type":"error","message":"invalid-channel-name"}"#;

/// User lacks permission to manage channels.
pub const CHANNEL_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"channel-permission-denied"}"#;

pub const CHANNEL_CREATION_FAILED: &str = r#"{"type":"error","message":"channel-creation-failed"}"#;

pub const CHANNEL_DELETION_FAILED: &str = r#"{"type":"error","message":"channel-deletion-failed"}"#;

pub const CANNOT_DELETE_GENERAL: &str = r#"{"type":"error","message":"cannot-delete-general"}"#;

/// Cannot rename the general channel (it is re-seeded by name on startup).
pub const CANNOT_RENAME_GENERAL: &str = r#"{"type":"error","message":"cannot-rename-general"}"#;

/// Another channel already uses the requested name.
pub const CHANNEL_NAME_TAKEN: &str = r#"{"type":"error","message":"channel-name-taken"}"#;

pub const CHANNEL_RENAME_FAILED: &str = r#"{"type":"error","message":"channel-rename-failed"}"#;

pub const MESSAGE_RATE_LIMIT: &str = r#"{"type":"error","message":"message-rate-limit"}"#;

/// The connection spent its frame budget; frames are dropped until it
/// refills. Sent once per run of refusals, not per dropped frame.
pub const FRAME_RATE_LIMIT: &str = r#"{"type":"error","message":"frame-rate-limit"}"#;

/// Sender's roles do not grant permission to send messages.
pub const SEND_PERMISSION_DENIED: &str = r#"{"type":"error","message":"send-permission-denied"}"#;

/// Message content exceeds the maximum allowed length.
pub const MESSAGE_TOO_LONG: &str = r#"{"type":"error","message":"message-too-long"}"#;

pub const INVALID_VOICE_QUALITY: &str = r#"{"type":"error","message":"invalid-voice-quality"}"#;

pub const INVALID_VOICE_BITRATE: &str = r#"{"type":"error","message":"invalid-voice-bitrate"}"#;
/// A voice channel user limit outside `0..=MAX_VOICE_USER_LIMIT`.
pub const INVALID_VOICE_USER_LIMIT: &str =
    r#"{"type":"error","message":"invalid-voice-user-limit"}"#;

pub const UNKNOWN_VOICE_CHANNEL: &str = r#"{"type":"error","message":"unknown-voice-channel"}"#;

/// The voice channel is already at `MAX_VOICE_CHANNEL_USERS`. Mesh audio
/// costs one connection per pair, so the cap is a capacity limit, not a
/// permission one — the same user is welcome once somebody leaves.
pub const VOICE_CHANNEL_FULL: &str = r#"{"type":"error","message":"voice-channel-full"}"#;

/// An `sfu-offer` the server could not take: the SFU is off, the channel is
/// not in SFU mode, or the SDP did not parse. The client falls back to
/// whatever the channel's mode says and tries again on the next change.
pub const SFU_OFFER_REJECTED: &str = r#"{"type":"error","message":"sfu-offer-rejected"}"#;

pub const VOICE_CHANNEL_UPDATE_FAILED: &str =
    r#"{"type":"error","message":"voice-channel-update-failed"}"#;

/// Requested breakout room count is outside the accepted range.
pub const INVALID_BREAKOUT_ROOMS: &str = r#"{"type":"error","message":"invalid-breakout-rooms"}"#;

/// The channel already has breakout rooms open, or is itself a breakout room.
pub const BREAKOUT_ALREADY_OPEN: &str = r#"{"type":"error","message":"breakout-already-open"}"#;

/// The server could not create the breakout rooms.
pub const BREAKOUT_CREATE_FAILED: &str = r#"{"type":"error","message":"breakout-create-failed"}"#;

/// User lacks permission to manage roles.
pub const ROLE_PERMISSION_DENIED: &str = r#"{"type":"error","message":"role-permission-denied"}"#;

/// Target user for role change is not connected.
pub const ROLE_TARGET_NOT_FOUND: &str = r#"{"type":"error","message":"role-target-not-found"}"#;

pub const ROLE_UPDATE_FAILED: &str = r#"{"type":"error","message":"role-update-failed"}"#;

/// The referenced role definition does not exist.
pub const ROLE_NOT_FOUND: &str = r#"{"type":"error","message":"role-not-found"}"#;

pub const ROLE_NAME_TAKEN: &str = r#"{"type":"error","message":"role-name-taken"}"#;

/// The role is protected (the default `@everyone` or the Owner role) and
/// cannot be deleted or reassigned.
pub const ROLE_PROTECTED: &str = r#"{"type":"error","message":"role-protected"}"#;

pub const ROLE_LIMIT_REACHED: &str = r#"{"type":"error","message":"role-limit-reached"}"#;

pub const INVALID_ROLE_NAME: &str = r#"{"type":"error","message":"invalid-role-name"}"#;

pub const INVALID_ROLE_COLOR: &str = r#"{"type":"error","message":"invalid-role-color"}"#;

/// Role icon did not reference a stored upload within the size cap.
pub const INVALID_ROLE_ICON: &str = r#"{"type":"error","message":"invalid-role-icon"}"#;

/// Role permission mask contained unknown bits.
pub const INVALID_ROLE_PERMISSIONS: &str =
    r#"{"type":"error","message":"invalid-role-permissions"}"#;

pub const INVALID_CATEGORY_NAME: &str = r#"{"type":"error","message":"invalid-category-name"}"#;

pub const CATEGORY_CREATION_FAILED: &str =
    r#"{"type":"error","message":"category-creation-failed"}"#;

pub const CATEGORY_RENAME_FAILED: &str = r#"{"type":"error","message":"category-rename-failed"}"#;

pub const CATEGORY_DELETION_FAILED: &str =
    r#"{"type":"error","message":"category-deletion-failed"}"#;

pub const UNKNOWN_CATEGORY: &str = r#"{"type":"error","message":"unknown-category"}"#;

pub const CHANNEL_MOVE_FAILED: &str = r#"{"type":"error","message":"channel-move-failed"}"#;

/// Reorder request was malformed or referenced unknown channels/categories.
pub const REORDER_FAILED: &str = r#"{"type":"error","message":"reorder-failed"}"#;

/// User lacks permission to edit a channel's permission overrides.
pub const CHANNEL_OVERRIDE_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"channel-override-permission-denied"}"#;

/// A channel override request was malformed (bad target, kind or mask).
pub const INVALID_CHANNEL_OVERRIDE: &str =
    r#"{"type":"error","message":"invalid-channel-override"}"#;

/// The target of a channel override (role or user) could not be resolved.
pub const OVERRIDE_TARGET_NOT_FOUND: &str =
    r#"{"type":"error","message":"override-target-not-found"}"#;

/// Failed to persist a channel override change.
pub const CHANNEL_OVERRIDE_FAILED: &str = r#"{"type":"error","message":"channel-override-failed"}"#;

/// User may not read or write the key material of an encrypted channel:
/// they cannot see the channel, have no key binding, or tried to extend an
/// epoch they do not hold themselves.
pub const CHANNEL_KEY_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"channel-key-permission-denied"}"#;

/// A channel key frame was malformed: missing fields, an epoch out of range,
/// or a wrap that is not the size of a sealed 32-byte key.
pub const INVALID_CHANNEL_KEY: &str = r#"{"type":"error","message":"invalid-channel-key"}"#;

/// A key wrap was addressed to somebody who is not a member of the channel.
pub const CHANNEL_KEY_TARGET_NOT_MEMBER: &str =
    r#"{"type":"error","message":"channel-key-target-not-member"}"#;

/// Another member opened the same key epoch first; re-read and decide again.
pub const CHANNEL_KEY_EPOCH_CONFLICT: &str =
    r#"{"type":"error","message":"channel-key-epoch-conflict"}"#;

/// Storing or loading channel key material failed.
pub const CHANNEL_KEY_FAILED: &str = r#"{"type":"error","message":"channel-key-failed"}"#;

/// Encryption can only be switched on for a private channel.
pub const CHANNEL_NOT_PRIVATE: &str = r#"{"type":"error","message":"channel-not-private"}"#;

/// The channel does not use end-to-end encryption, so it holds no keys and
/// takes no encrypted messages.
pub const CHANNEL_NOT_ENCRYPTED: &str = r#"{"type":"error","message":"channel-not-encrypted"}"#;

/// The channel is end-to-end encrypted: it only accepts sealed payloads, never
/// plaintext message text.
pub const CHANNEL_REQUIRES_ENCRYPTION: &str =
    r#"{"type":"error","message":"channel-requires-encryption"}"#;

/// A message's sealed payload was malformed.
pub const INVALID_ENCRYPTED_MESSAGE: &str =
    r#"{"type":"error","message":"invalid-encrypted-message"}"#;

/// Avatar reference is not a stored upload within the size cap.
pub const INVALID_AVATAR: &str = r#"{"type":"error","message":"invalid-avatar"}"#;

/// Failed to persist the avatar change.
pub const AVATAR_UPDATE_FAILED: &str = r#"{"type":"error","message":"avatar-update-failed"}"#;

pub const INVALID_DISPLAY_NAME: &str = r#"{"type":"error","message":"invalid-display-name"}"#;

pub const INVALID_ABOUT: &str = r#"{"type":"error","message":"invalid-about"}"#;

/// A custom status line was too long, multi-line, or its expiry was in the
/// past or too far ahead.
pub const INVALID_STATUS_TEXT: &str = r#"{"type":"error","message":"invalid-status-text"}"#;

pub const PROFILE_UPDATE_FAILED: &str = r#"{"type":"error","message":"profile-update-failed"}"#;

pub const INVALID_NICKNAME: &str = r#"{"type":"error","message":"invalid-nickname"}"#;

/// User may not set this member's nickname (lacks the flag or does not
/// outrank them).
pub const NICKNAME_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"nickname-permission-denied"}"#;

pub const NICKNAME_UPDATE_FAILED: &str = r#"{"type":"error","message":"nickname-update-failed"}"#;

pub const INVALID_CHANNEL_TOPIC: &str = r#"{"type":"error","message":"invalid-channel-topic"}"#;

pub const UNKNOWN_CHANNEL: &str = r#"{"type":"error","message":"unknown-channel"}"#;

pub const TOPIC_UPDATE_FAILED: &str = r#"{"type":"error","message":"topic-update-failed"}"#;

/// User lacks permission for moderation actions (kick, ban, mute).
pub const MODERATION_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"moderation-permission-denied"}"#;

/// Moderation target could not be resolved to a connected user.
pub const MODERATION_TARGET_NOT_FOUND: &str =
    r#"{"type":"error","message":"moderation-target-not-found"}"#;

/// Moderation target outranks or equals the requester and is protected.
pub const MODERATION_TARGET_PROTECTED: &str =
    r#"{"type":"error","message":"moderation-target-protected"}"#;

/// Moderation actions cannot target the requester themselves.
pub const CANNOT_MODERATE_SELF: &str = r#"{"type":"error","message":"cannot-moderate-self"}"#;

pub const MODERATION_FAILED: &str = r#"{"type":"error","message":"moderation-failed"}"#;

/// Connection rejected because the user is banned.
pub const BANNED: &str = r#"{"type":"error","message":"banned"}"#;

/// Direct message target is not a known user on this server.
pub const DM_TARGET_NOT_FOUND: &str = r#"{"type":"error","message":"dm-target-not-found"}"#;

pub const CANNOT_DM_SELF: &str = r#"{"type":"error","message":"cannot-dm-self"}"#;

/// Direct message frame is missing or carries malformed encryption fields.
pub const INVALID_DM_PAYLOAD: &str = r#"{"type":"error","message":"invalid-dm-payload"}"#;

pub const DM_SEND_FAILED: &str = r#"{"type":"error","message":"dm-send-failed"}"#;

pub const DM_HISTORY_FAILED: &str = r#"{"type":"error","message":"dm-history-failed"}"#;

/// Pin target does not exist (unknown or deleted message).
pub const PIN_TARGET_NOT_FOUND: &str = r#"{"type":"error","message":"pin-target-not-found"}"#;

/// The channel already carries the maximum number of pins.
pub const PIN_LIMIT_REACHED: &str = r#"{"type":"error","message":"pin-limit-reached"}"#;

pub const PIN_FAILED: &str = r#"{"type":"error","message":"pin-failed"}"#;

/// Request requires an authenticated user name (presence not yet processed).
pub const NOT_AUTHENTICATED: &str = r#"{"type":"error","message":"not-authenticated"}"#;

/// Status update carried a missing or unknown status value.
pub const INVALID_STATUS: &str = r#"{"type":"error","message":"invalid-status"}"#;

pub const MUTED: &str = r#"{"type":"error","message":"muted"}"#;

/// Message ID is missing, malformed or out of range.
pub const INVALID_MESSAGE_ID: &str = r#"{"type":"error","message":"invalid-message-id"}"#;

pub const MESSAGE_NOT_FOUND: &str = r#"{"type":"error","message":"message-not-found"}"#;

/// The referenced message belongs to a different channel.
pub const MESSAGE_WRONG_CHANNEL: &str = r#"{"type":"error","message":"message-wrong-channel"}"#;

/// Requester may not delete or edit this message.
pub const MESSAGE_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"message-permission-denied"}"#;

/// A purge count is missing, not a number, or outside 1..=`MAX_PURGE_COUNT`.
pub const INVALID_PURGE_COUNT: &str = r#"{"type":"error","message":"invalid-purge-count"}"#;

/// A report reason longer than `MAX_REPORT_REASON_LENGTH`.
pub const REPORT_REASON_TOO_LONG: &str = r#"{"type":"error","message":"report-reason-too-long"}"#;

/// The report to resolve no longer exists, or is in a channel the requester
/// does not moderate.
pub const REPORT_NOT_FOUND: &str = r#"{"type":"error","message":"report-not-found"}"#;

pub const REPORT_FAILED: &str = r#"{"type":"error","message":"report-failed"}"#;

pub const MESSAGE_DELETE_FAILED: &str = r#"{"type":"error","message":"message-delete-failed"}"#;

pub const MESSAGE_EDIT_FAILED: &str = r#"{"type":"error","message":"message-edit-failed"}"#;

/// Replacement message text is missing or invalid.
pub const INVALID_MESSAGE_TEXT: &str = r#"{"type":"error","message":"invalid-message-text"}"#;

/// Reaction action was neither `add` nor `remove`.
pub const INVALID_REACTION_ACTION: &str = r#"{"type":"error","message":"invalid-reaction-action"}"#;

/// Reaction emoji is missing or malformed.
pub const INVALID_EMOJI: &str = r#"{"type":"error","message":"invalid-emoji"}"#;

pub const REACTION_FAILED: &str = r#"{"type":"error","message":"reaction-failed"}"#;

/// The message already carries `MAX_REACTIONS_PER_MESSAGE` distinct emojis;
/// joining one of them still works.
pub const REACTION_LIMIT: &str = r#"{"type":"error","message":"reaction-limit"}"#;

/// The message a reply targets no longer exists.
pub const REPLY_TARGET_NOT_FOUND: &str = r#"{"type":"error","message":"reply-target-not-found"}"#;

/// The message a forward names cannot be read by the requester — it does not
/// exist, or it sits in a channel they cannot see. Deliberately one code for
/// both, so probing ids cannot tell the two apart.
pub const FORWARD_SOURCE_NOT_FOUND: &str =
    r#"{"type":"error","message":"forward-source-not-found"}"#;

/// One end of a forward is an end-to-end encrypted channel, so the server
/// holds no copy of the message it would have to make.
pub const CANNOT_FORWARD_ENCRYPTED: &str =
    r#"{"type":"error","message":"cannot-forward-encrypted"}"#;

/// The message a forward names is ephemeral; copying it would outlive the
/// expiry its author chose.
pub const CANNOT_FORWARD_EPHEMERAL: &str =
    r#"{"type":"error","message":"cannot-forward-ephemeral"}"#;

/// A poll's options are missing, too few, too many, blank or too long, or
/// a vote names an option the poll does not have.
pub const INVALID_POLL: &str = r#"{"type":"error","message":"invalid-poll"}"#;

/// A poll was posted into, or voted on in, an end-to-end encrypted channel.
/// The server counts the votes, so it would have to see them.
pub const CANNOT_POLL_ENCRYPTED: &str = r#"{"type":"error","message":"cannot-poll-encrypted"}"#;

/// The message a forward names is a poll. A copy would start a second,
/// empty tally under the original author's name.
pub const CANNOT_FORWARD_POLL: &str = r#"{"type":"error","message":"cannot-forward-poll"}"#;

pub const POLL_VOTE_FAILED: &str = r#"{"type":"error","message":"poll-vote-failed"}"#;

/// The message a forward names carries no text, image or attachment to copy.
pub const NOTHING_TO_FORWARD: &str = r#"{"type":"error","message":"nothing-to-forward"}"#;

/// The message is a forward. Its words are somebody else's, so its author —
/// the forwarder — may delete it but never rewrite it.
pub const CANNOT_EDIT_FORWARD: &str = r#"{"type":"error","message":"cannot-edit-forward"}"#;

pub const THREAD_LOAD_FAILED: &str = r#"{"type":"error","message":"thread-load-failed"}"#;

/// User lacks permission to manage custom server emojis.
pub const EMOJI_PERMISSION_DENIED: &str = r#"{"type":"error","message":"emoji-permission-denied"}"#;

pub const INVALID_EMOJI_NAME: &str = r#"{"type":"error","message":"invalid-emoji-name"}"#;

/// Custom emoji URL does not point at a valid uploaded image.
pub const INVALID_EMOJI_URL: &str = r#"{"type":"error","message":"invalid-emoji-url"}"#;

pub const EMOJI_NAME_TAKEN: &str = r#"{"type":"error","message":"emoji-name-taken"}"#;

pub const EMOJI_LIMIT_REACHED: &str = r#"{"type":"error","message":"emoji-limit-reached"}"#;

pub const EMOJI_UPDATE_FAILED: &str = r#"{"type":"error","message":"emoji-update-failed"}"#;

pub const EMOJI_NOT_FOUND: &str = r#"{"type":"error","message":"emoji-not-found"}"#;

/// User lacks permission to mint, list or revoke invites.
pub const INVITE_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"invite-permission-denied"}"#;

/// The requested expiry or use limit is outside the accepted range.
pub const INVALID_INVITE_OPTIONS: &str = r#"{"type":"error","message":"invalid-invite-options"}"#;

/// The server already holds as many invites as it allows.
pub const INVITE_LIMIT_REACHED: &str = r#"{"type":"error","message":"invite-limit-reached"}"#;

/// The invite named for revocation does not exist (any more).
pub const INVITE_NOT_FOUND: &str = r#"{"type":"error","message":"invite-not-found"}"#;

pub const INVITE_UPDATE_FAILED: &str = r#"{"type":"error","message":"invite-update-failed"}"#;

/// User lacks permission to manage soundboard sounds.
pub const SOUND_PERMISSION_DENIED: &str = r#"{"type":"error","message":"sound-permission-denied"}"#;

/// User lacks permission to play soundboard sounds.
pub const SOUNDBOARD_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"soundboard-permission-denied"}"#;

pub const INVALID_SOUND_NAME: &str = r#"{"type":"error","message":"invalid-sound-name"}"#;

/// The referenced upload is not a usable sound file.
pub const INVALID_SOUND_FILE: &str = r#"{"type":"error","message":"invalid-sound-file"}"#;

pub const SOUND_NAME_TAKEN: &str = r#"{"type":"error","message":"sound-name-taken"}"#;

/// The server's soundboard is full.
pub const SOUND_LIMIT_REACHED: &str = r#"{"type":"error","message":"sound-limit-reached"}"#;

pub const SOUND_UPDATE_FAILED: &str = r#"{"type":"error","message":"sound-update-failed"}"#;

pub const SOUND_NOT_FOUND: &str = r#"{"type":"error","message":"sound-not-found"}"#;

/// Sounds are being played too quickly by this user.
pub const SOUNDBOARD_COOLDOWN: &str = r#"{"type":"error","message":"soundboard-cooldown"}"#;

/// User lacks permission to edit the server identity.
pub const IDENTITY_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"identity-permission-denied"}"#;

pub const INVALID_SERVER_NAME: &str = r#"{"type":"error","message":"invalid-server-name"}"#;

pub const INVALID_SERVER_DESCRIPTION: &str =
    r#"{"type":"error","message":"invalid-server-description"}"#;

pub const INVALID_WELCOME_MESSAGE: &str = r#"{"type":"error","message":"invalid-welcome-message"}"#;

/// Server icon URL does not point at a valid uploaded image.
pub const INVALID_SERVER_ICON: &str = r#"{"type":"error","message":"invalid-server-icon"}"#;

pub const IDENTITY_UPDATE_FAILED: &str = r#"{"type":"error","message":"identity-update-failed"}"#;

pub const MISSING_BOT_TOKEN: &str = r#"{"type":"error","message":"missing-bot-token"}"#;

/// Bot token is unknown or the bot is deactivated.
pub const INVALID_BOT_TOKEN: &str = r#"{"type":"error","message":"invalid-bot-token"}"#;

/// User lacks permission to change the server-wide stats toggle.
pub const STATS_PERMISSION_DENIED: &str = r#"{"type":"error","message":"stats-permission-denied"}"#;

/// Requested stats are not available (tracking disabled or target not opted in).
pub const STATS_NOT_AVAILABLE: &str = r#"{"type":"error","message":"stats-not-available"}"#;

pub const STATS_UPDATE_FAILED: &str = r#"{"type":"error","message":"stats-update-failed"}"#;

/// User lacks permission to change the screen share bitrate cap.
pub const SCREENSHARE_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"screenshare-permission-denied"}"#;

pub const INVALID_SCREENSHARE_BITRATE: &str =
    r#"{"type":"error","message":"invalid-screenshare-bitrate"}"#;

pub const SCREENSHARE_UPDATE_FAILED: &str =
    r#"{"type":"error","message":"screenshare-update-failed"}"#;

/// User lacks permission to change the upload policy.
pub const UPLOAD_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"upload-permission-denied"}"#;

/// Upload size cap or category list failed validation.
pub const INVALID_UPLOAD_CONFIG: &str = r#"{"type":"error","message":"invalid-upload-config"}"#;

pub const UPLOAD_CONFIG_UPDATE_FAILED: &str =
    r#"{"type":"error","message":"upload-config-update-failed"}"#;

pub const INVALID_WIKI_SLUG: &str = r#"{"type":"error","message":"invalid-wiki-slug"}"#;

pub const INVALID_WIKI_TITLE: &str = r#"{"type":"error","message":"invalid-wiki-title"}"#;

/// Wiki page body exceeds the maximum allowed size.
pub const WIKI_BODY_TOO_LARGE: &str = r#"{"type":"error","message":"wiki-body-too-large"}"#;

pub const WIKI_SLUG_TAKEN: &str = r#"{"type":"error","message":"wiki-slug-taken"}"#;

pub const WIKI_PAGE_NOT_FOUND: &str = r#"{"type":"error","message":"wiki-page-not-found"}"#;

pub const WIKI_PAGE_LIMIT_REACHED: &str = r#"{"type":"error","message":"wiki-page-limit-reached"}"#;

/// The referenced wiki revision has been pruned or never existed.
pub const WIKI_REVISION_NOT_FOUND: &str = r#"{"type":"error","message":"wiki-revision-not-found"}"#;

pub const WIKI_SAVE_FAILED: &str = r#"{"type":"error","message":"wiki-save-failed"}"#;

/// Sender must wait out the server's slow mode before posting again.
pub const SLOW_MODE: &str = r#"{"type":"error","message":"slow-mode"}"#;

/// User lacks permission to change the chat policy (slow mode, message
/// length cap, profanity filter).
pub const CHAT_SETTINGS_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"chat-settings-permission-denied"}"#;

pub const INVALID_CHAT_SETTINGS: &str = r#"{"type":"error","message":"invalid-chat-settings"}"#;

pub const CHAT_SETTINGS_UPDATE_FAILED: &str =
    r#"{"type":"error","message":"chat-settings-update-failed"}"#;

/// An auto-moderation rule refused the message. Covers both the delete and
/// the mute action: the message did not go out either way, and the mute
/// itself is announced by the `user-muted` frame that follows.
pub const AUTOMOD_BLOCKED: &str = r#"{"type":"error","message":"automod-blocked"}"#;

/// User lacks permission to read or change the auto-moderation rules.
pub const AUTOMOD_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"automod-permission-denied"}"#;

/// An auto-moderation rule failed validation; nothing was stored.
pub const INVALID_AUTOMOD_RULES: &str = r#"{"type":"error","message":"invalid-automod-rules"}"#;

/// An auto-moderation rule's *pattern* was refused: a regular expression that
/// does not compile, or a whole-word pattern with a space in it. Told apart
/// from the frame being invalid because it is the one an operator can fix by
/// looking at what they typed.
pub const INVALID_AUTOMOD_PATTERN: &str = r#"{"type":"error","message":"invalid-automod-pattern"}"#;

pub const AUTOMOD_UPDATE_FAILED: &str = r#"{"type":"error","message":"automod-update-failed"}"#;

/// User lacks permission to change the voice defaults.
pub const VOICE_DEFAULTS_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"voice-defaults-permission-denied"}"#;

pub const VOICE_DEFAULTS_UPDATE_FAILED: &str =
    r#"{"type":"error","message":"voice-defaults-update-failed"}"#;

/// User lacks permission for a Danger Zone action (purge/reset).
pub const MAINTENANCE_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"maintenance-permission-denied"}"#;

/// The purge or reset did not carry the required confirmation phrase.
pub const MAINTENANCE_NOT_CONFIRMED: &str =
    r#"{"type":"error","message":"maintenance-not-confirmed"}"#;

/// A Danger Zone action failed part-way; the database was left unchanged.
pub const MAINTENANCE_FAILED: &str = r#"{"type":"error","message":"maintenance-failed"}"#;

/// User lacks permission to read the audit log (`VIEW_AUDIT_LOG`).
pub const AUDIT_LOG_PERMISSION_DENIED: &str =
    r#"{"type":"error","message":"audit-log-permission-denied"}"#;

pub const AUDIT_LOG_FAILED: &str = r#"{"type":"error","message":"audit-log-failed"}"#;

/// A reminder or scheduled message named a time that is unparseable, already
/// past, inside the minimum lead time or beyond the maximum horizon.
pub const INVALID_SCHEDULE_TIME: &str = r#"{"type":"error","message":"invalid-schedule-time"}"#;

/// The user already holds the maximum number of scheduled messages.
pub const SCHEDULE_LIMIT_REACHED: &str = r#"{"type":"error","message":"schedule-limit-reached"}"#;

/// The named scheduled message does not exist, or belongs to somebody else.
/// One code for both, so probing ids cannot tell the two apart.
pub const SCHEDULED_MESSAGE_NOT_FOUND: &str =
    r#"{"type":"error","message":"scheduled-message-not-found"}"#;

pub const SCHEDULE_FAILED: &str = r#"{"type":"error","message":"schedule-failed"}"#;

/// A reminder carried no note, or one longer than the limit.
pub const INVALID_REMINDER: &str = r#"{"type":"error","message":"invalid-reminder"}"#;

/// The user already holds the maximum number of reminders.
pub const REMINDER_LIMIT_REACHED: &str = r#"{"type":"error","message":"reminder-limit-reached"}"#;

/// The named reminder does not exist, or belongs to somebody else.
pub const REMINDER_NOT_FOUND: &str = r#"{"type":"error","message":"reminder-not-found"}"#;

pub const REMINDER_FAILED: &str = r#"{"type":"error","message":"reminder-failed"}"#;

/// A message pinged `@here` or a role without `MENTION_GROUPS`. The whole
/// message is refused rather than sent without the ping, so the sender learns
/// that nobody was notified instead of assuming they were.
pub const GROUP_MENTION_DENIED: &str = r#"{"type":"error","message":"group-mention-denied"}"#;

/// A message's `mentions` field was malformed or named a role that does not
/// exist (or `@everyone`, which is not a role one can ping).
pub const INVALID_MENTIONS: &str = r#"{"type":"error","message":"invalid-mentions"}"#;

/// The poke target is not online, is the sender, or is not a member at all.
/// One code for all three: a poke reaches someone now or not at all.
pub const POKE_UNAVAILABLE: &str = r#"{"type":"error","message":"poke-unavailable"}"#;

/// The sender poked again inside the cooldown.
pub const POKE_COOLDOWN: &str = r#"{"type":"error","message":"poke-cooldown"}"#;

/// The callee is not online, is the caller, or is not a member at all. One
/// code for all three, as for a poke: someone appearing offline must answer
/// exactly like someone who is gone.
pub const CALL_UNAVAILABLE: &str = r#"{"type":"error","message":"call-unavailable"}"#;

/// The caller or the callee is already in a direct call, ringing or answered.
pub const CALL_BUSY: &str = r#"{"type":"error","message":"call-busy"}"#;
