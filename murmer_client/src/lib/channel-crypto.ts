/*
  End-to-end encryption for private channels.

  A channel is not a pair of people, so it cannot reuse the DM construction:
  there is no two-party shared secret to derive. Instead an encrypted channel
  has one 32-byte symmetric key, and messages are sealed with nacl.secretbox
  (XSalsa20-Poly1305) under it. Distribution is the part that uses the identity
  keys: the channel key is *wrapped* for each member with nacl.box, exactly
  like a DM, so the server stores one opaque blob per member and can open none
  of them.

  A wrap is layered when the member published post-quantum keys (pq-keys.ts):
  the channel key is first sealed with secretbox under a secret encapsulated
  to the member's X-Wing key, and that, with the X-Wing ciphertext in front,
  is what goes into the nacl.box. The box still authenticates the wrapping
  member — the server must not be able to slip anyone a channel key it chose,
  and forging that takes a live break, so classical authentication holds for
  now. The inner layer is what keeps the key confidential against "harvest
  now, decrypt later": a database copy opened by a future break of X25519
  still meets ML-KEM. One classical wrap exposes the whole epoch, which is
  why the store rotates once every member can take a layered one.

  Keys are versioned by an integer epoch, carried on every message. Admitting a
  member wraps the current key for them; removing one starts a new epoch that
  is simply never wrapped for them — which is what makes a removal take effect
  rather than being a UI change. Old epochs stay wrapped for the members who
  had them, so history keeps opening.

  What this does and does not buy, stated plainly:
  - The server stores and relays ciphertext only. An operator reading the
    database, or the traffic, learns who posted when and how long the message
    was, not what it said.
  - The server is still the *directory*: it decides who is on the member roster
    and hands out the identity keys the roster is wrapped for. A malicious
    server can therefore put a key it controls on the roster. stores/peerKeys.ts
    pins every member's key on first use and blocks wrapping for a changed key,
    which limits that to first contact, the same bound DMs have.
  - There is no forward secrecy within an epoch: whoever holds an epoch's key
    can read every message sent under it, forever.
  - Uploaded files are sealed too, each under a fresh key of its own that
    travels inside the message (`sealFile`). The server stores ciphertext
    under a nameless key; it still learns the file's size and, from the
    upload's extension, its category.
*/
import nacl from 'tweetnacl';
import { fromBase64, toBase64 } from './keypair';
import { dhKeys } from './dm-crypto';
import { ml_kem768_x25519 } from '@noble/post-quantum/hybrid.js';
import type { AttachmentInfo } from './types';

/** Bytes of a channel key. `nacl.secretbox` takes exactly this many. */
export const CHANNEL_KEY_LENGTH = nacl.secretbox.keyLength;

/** A channel key sealed for one member. */
export interface WrappedChannelKey {
  /** Base64 of the 24-byte NaCl box nonce. */
  nonce: string;
  /** Base64 of the box ciphertext over the raw channel key. */
  wrappedKey: string;
}

/** A message's sealed envelope as it travels on the wire and is stored. */
export interface SealedMessage {
  /** Which channel key version the ciphertext is under. */
  epoch: number;
  /** Base64 of the 24-byte secretbox nonce. */
  nonce: string;
  /** Base64 of the secretbox ciphertext. */
  ciphertext: string;
}

/**
 * Everything about a message that would otherwise sit in the clear on the
 * server. Kept a JSON object rather than a bare string so an attachment, an
 * image and a reply's quoted snippet are covered by the same seal as the text
 * — the server rebuilds reply quotes from stored plaintext, which an encrypted
 * channel has none of, so the quote travels here instead.
 */
export interface ChannelMessagePayload {
  text?: string;
  image?: string;
  attachment?: AttachmentInfo;
  /** The image is a spoiler. Sealed with it, since it says something about it. */
  spoiler?: boolean;
  /** Quoted snippet of the message being replied to. */
  replyText?: string;
  /** Key of the sealed image file, see `sealFile`. */
  imageKey?: string;
}

/** A fresh random channel key, base64 encoded. */
export function generateChannelKey(): string {
  return toBase64(nacl.randomBytes(CHANNEL_KEY_LENGTH));
}

/** Bytes of the X-Wing ciphertext at the front of a layered wrap. */
const KEM_CIPHERTEXT_LENGTH = ml_kem768_x25519.lengths.cipherText!;

/**
 * Seal a channel key for one member. With `recipientKem`, the member's
 * verified X-Wing key, the wrap is layered (see the module comment);
 * without, it is the classical box alone. Returns null if a key is malformed.
 */
export function wrapChannelKey(
  channelKey: string,
  recipientEdPublicKey: string,
  myEdSecretKey: string,
  recipientKem?: string
): WrappedChannelKey | null {
  const keys = dhKeys(recipientEdPublicKey, myEdSecretKey);
  if (!keys) return null;
  let raw: Uint8Array;
  try {
    raw = fromBase64(channelKey);
  } catch {
    return null;
  }
  if (raw.length !== CHANNEL_KEY_LENGTH) return null;
  const nonce = nacl.randomBytes(nacl.box.nonceLength);
  let content = raw;
  if (recipientKem) {
    let encapsulated: { cipherText: Uint8Array; sharedSecret: Uint8Array };
    try {
      encapsulated = ml_kem768_x25519.encapsulate(fromBase64(recipientKem));
    } catch {
      return null;
    }
    // The shared secret is fresh for this wrap, so reusing the box nonce
    // under it never repeats a key/nonce pair.
    const inner = nacl.secretbox(raw, nonce, encapsulated.sharedSecret);
    content = new Uint8Array(encapsulated.cipherText.length + inner.length);
    content.set(encapsulated.cipherText);
    content.set(inner, encapsulated.cipherText.length);
  }
  const box = nacl.box(content, nonce, keys.peerPublic, keys.mySecret);
  return { nonce: toBase64(nonce), wrappedKey: toBase64(box) };
}

/**
 * Open a wrap addressed to us. `senderEdPublicKey` is the member who wrapped
 * it — the box shared secret is symmetric, so their public key plus our secret
 * reproduces what they sealed with. A layered wrap is opened further with our
 * X-Wing secret; a classical one, which older epochs hold, needs none.
 *
 * Returns the base64 channel key, or null when the wrap does not authenticate
 * (a substituted sender key, a corrupted blob) or does not contain a key of
 * the right length.
 */
export function unwrapChannelKey(
  nonce: string,
  wrappedKey: string,
  senderEdPublicKey: string,
  myEdSecretKey: string,
  myKemSecret?: Uint8Array
): string | null {
  const keys = dhKeys(senderEdPublicKey, myEdSecretKey);
  if (!keys) return null;
  try {
    const nonceBytes = fromBase64(nonce);
    const opened = nacl.box.open(
      fromBase64(wrappedKey),
      nonceBytes,
      keys.peerPublic,
      keys.mySecret
    );
    if (!opened) return null;
    if (opened.length === CHANNEL_KEY_LENGTH) return toBase64(opened);
    const layered = KEM_CIPHERTEXT_LENGTH + CHANNEL_KEY_LENGTH + nacl.secretbox.overheadLength;
    if (!myKemSecret || opened.length !== layered) return null;
    const secret = ml_kem768_x25519.decapsulate(
      opened.subarray(0, KEM_CIPHERTEXT_LENGTH),
      myKemSecret
    );
    const inner = nacl.secretbox.open(opened.subarray(KEM_CIPHERTEXT_LENGTH), nonceBytes, secret);
    return inner && inner.length === CHANNEL_KEY_LENGTH ? toBase64(inner) : null;
  } catch {
    return null;
  }
}

/** Seal a message payload under a channel key. Returns null on a bad key. */
export function encryptChannelMessage(
  payload: ChannelMessagePayload,
  epoch: number,
  channelKey: string
): SealedMessage | null {
  let raw: Uint8Array;
  try {
    raw = fromBase64(channelKey);
  } catch {
    return null;
  }
  if (raw.length !== CHANNEL_KEY_LENGTH) return null;
  const nonce = nacl.randomBytes(nacl.secretbox.nonceLength);
  const box = nacl.secretbox(new TextEncoder().encode(JSON.stringify(payload)), nonce, raw);
  return { epoch, nonce: toBase64(nonce), ciphertext: toBase64(box) };
}

/**
 * Open a sealed message. Returns null when the ciphertext does not
 * authenticate under the key (wrong epoch's key, tampered data) or when the
 * plaintext is not the JSON object this module writes — callers render a
 * placeholder in either case rather than dropping the message, so a member who
 * cannot read one still sees that it exists.
 */
export function decryptChannelMessage(
  sealed: SealedMessage,
  channelKey: string
): ChannelMessagePayload | null {
  let raw: Uint8Array;
  try {
    raw = fromBase64(channelKey);
  } catch {
    return null;
  }
  if (raw.length !== CHANNEL_KEY_LENGTH) return null;
  let opened: Uint8Array | null;
  try {
    opened = nacl.secretbox.open(fromBase64(sealed.ciphertext), fromBase64(sealed.nonce), raw);
  } catch {
    return null;
  }
  if (!opened) return null;
  try {
    const parsed: unknown = JSON.parse(new TextDecoder().decode(opened));
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    return parsed as ChannelMessagePayload;
  } catch {
    return null;
  }
}

/**
 * Read a sealed envelope off a server frame, rejecting anything that is not
 * one. Server frames are untrusted input like any other; a malformed `enc`
 * must read as "cannot decrypt", never as a partially-filled envelope.
 */
export function parseSealedMessage(value: unknown): SealedMessage | null {
  if (!value || typeof value !== 'object') return null;
  const raw = value as Record<string, unknown>;
  if (typeof raw.epoch !== 'number' || !Number.isInteger(raw.epoch) || raw.epoch < 1) return null;
  if (typeof raw.nonce !== 'string' || typeof raw.ciphertext !== 'string') return null;
  return { epoch: raw.epoch, nonce: raw.nonce, ciphertext: raw.ciphertext };
}

/**
 * Short fingerprint of a channel key for out-of-band comparison: two members
 * reading the same groups aloud are holding the same key, so nobody has been
 * handed a separate one.
 */
export function channelKeyFingerprint(channelKey: string): string {
  let raw: Uint8Array;
  try {
    raw = fromBase64(channelKey);
  } catch {
    return '';
  }
  const digest = nacl.hash(raw);
  const hex = [...digest.slice(0, 8)]
    .map((b) => b.toString(16).padStart(2, '0').toUpperCase())
    .join('');
  return hex.replace(/(.{4})(?=.)/g, '$1 ');
}

/**
 * Seal a file's bytes for upload under a fresh key of its own: the nonce, then
 * the secretbox. A file key rather than the channel key, so the key that opens
 * the file is exactly what the message carries, whatever epoch it was sent in.
 */
export function sealFile(bytes: Uint8Array): { data: Uint8Array<ArrayBuffer>; key: string } {
  const key = nacl.randomBytes(nacl.secretbox.keyLength);
  const nonce = nacl.randomBytes(nacl.secretbox.nonceLength);
  const box = nacl.secretbox(bytes, nonce, key);
  const data = new Uint8Array(nonce.length + box.length);
  data.set(nonce);
  data.set(box, nonce.length);
  return { data, key: toBase64(key) };
}

/** Open a file sealed by `sealFile`. Null when it does not authenticate. */
export function openFile(data: Uint8Array, key: string): Uint8Array<ArrayBuffer> | null {
  let raw: Uint8Array;
  try {
    raw = fromBase64(key);
  } catch {
    return null;
  }
  const nonceLength = nacl.secretbox.nonceLength;
  if (raw.length !== nacl.secretbox.keyLength || data.length < nonceLength) return null;
  // tweetnacl allocates a plain ArrayBuffer; its types just do not say so.
  return nacl.secretbox.open(
    data.subarray(nonceLength),
    data.subarray(0, nonceLength),
    raw
  ) as Uint8Array<ArrayBuffer> | null;
}
