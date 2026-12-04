/*
  End-to-end encryption for direct messages.

  Each user's long-term Ed25519 identity key (keypair.ts) doubles as their DM
  encryption key: both sides convert it to X25519 with ed2curve and encrypt
  with nacl.box (X25519 + XSalsa20-Poly1305). The box shared secret is
  symmetric — ECDH(mySecret, peerPublic) equals ECDH(peerSecret, myPublic) —
  so a single ciphertext is readable by exactly the two participants, and the
  sender can decrypt their own sent history with the same peer key. The
  server only relays and stores nonce/ciphertext pairs.

  When the peer published post-quantum keys (pq-keys.ts), a DM is *layered*
  instead and sent with `v: 2`. The text, together with both parties'
  identity keys, is sealed with secretbox under a fresh message key; that key
  is wrapped twice, under secrets encapsulated to the recipient's and to the
  sender's own X-Wing key (so both ends can re-read it), and everything goes
  into the same nacl.box as before. The box still authenticates the sender;
  the inner layer is what a future break of X25519 meets in a database copy.
  The identity keys inside are checked on open, so the server can no longer
  show one party's own words back to them as the other's (P3-02).

  Trust model: the server is the key directory (first key to claim a name is
  bound permanently). A malicious server could substitute keys on first
  contact; stores/peerKeys.ts pins keys on first use and flags changes, and
  dmFingerprint() supports out-of-band verification. There is no forward
  secrecy — a stolen keypair decrypts all past DMs.
*/
import nacl from 'tweetnacl';
import ed2curve from 'ed2curve';
import { ml_kem768_x25519 } from '@noble/post-quantum/hybrid.js';
import { fromBase64, toBase64, type KeyPair } from './keypair';

export interface EncryptedDm {
  /** 2 for a layered DM; absent for the classical box. */
  v?: 2;
  /** Base64 of the 24-byte NaCl box nonce. */
  nonce: string;
  /** Base64 of the box ciphertext (plaintext + 16-byte authenticator). */
  ciphertext: string;
}

/** Convert both parties' Ed25519 keys to the X25519 pair nacl.box needs.
 *  Returns null if either key is malformed (e.g. a corrupted binding).
 *
 *  The length checks are load-bearing: ed2curve does not validate its input,
 *  and happily derives a 32-byte X25519 key from a truncated or overlong
 *  Ed25519 one. Without them a wrong-length peer key yields a ciphertext
 *  nobody can open — the sender believes the DM went out while the peer sees a
 *  permanent decrypt-failure placeholder. Failing here instead makes callers
 *  take the honest "cannot encrypt" path.
 *
 *  Shared with channel-crypto.ts, which wraps a channel key for a member with
 *  the same primitive and the same trust model: a box between two identity
 *  keys, with the server as the directory that hands them out. */
export function dhKeys(
  peerEdPublicKey: string,
  myEdSecretKey: string
): { peerPublic: Uint8Array; mySecret: Uint8Array } | null {
  try {
    const peerBytes = fromBase64(peerEdPublicKey);
    const myBytes = fromBase64(myEdSecretKey);
    if (
      peerBytes.length !== nacl.sign.publicKeyLength ||
      myBytes.length !== nacl.sign.secretKeyLength
    ) {
      return null;
    }
    const peerPublic = ed2curve.convertPublicKey(peerBytes);
    const mySecret = ed2curve.convertSecretKey(myBytes);
    return peerPublic && mySecret ? { peerPublic, mySecret } : null;
  } catch {
    return null;
  }
}

/** Encrypt a DM for the peer (and, via the shared secret, for ourselves). */
export function encryptDm(
  text: string,
  peerEdPublicKey: string,
  myEdSecretKey: string
): EncryptedDm | null {
  const keys = dhKeys(peerEdPublicKey, myEdSecretKey);
  if (!keys) return null;
  const nonce = nacl.randomBytes(nacl.box.nonceLength);
  const box = nacl.box(new TextEncoder().encode(text), nonce, keys.peerPublic, keys.mySecret);
  return { nonce: toBase64(nonce), ciphertext: toBase64(box) };
}

/** Decrypt a DM sent to or by us in a conversation with the given peer.
 *  Returns null when the payload does not authenticate (wrong key, tampered
 *  or corrupted data) — callers render a placeholder in that case. */
export function decryptDm(
  nonce: string,
  ciphertext: string,
  peerEdPublicKey: string,
  myEdSecretKey: string
): string | null {
  const keys = dhKeys(peerEdPublicKey, myEdSecretKey);
  if (!keys) return null;
  try {
    const opened = nacl.box.open(
      fromBase64(ciphertext),
      fromBase64(nonce),
      keys.peerPublic,
      keys.mySecret
    );
    return opened ? new TextDecoder().decode(opened) : null;
  } catch {
    return null;
  }
}

/** Bytes of one X-Wing ciphertext, and of the message key wrapped under it. */
const KEM_CT = ml_kem768_x25519.lengths.cipherText!;
const WRAP = nacl.secretbox.keyLength + nacl.secretbox.overheadLength;

/** What a layered DM seals, so the reader can check who it was between. */
interface LayeredPayload {
  from: string;
  to: string;
  text: string;
}

/**
 * Encrypt a DM as layered (see the module comment). `peerKem` is the peer's
 * verified X-Wing key, `myKem` our own. Returns null on a malformed key.
 *
 * Layout inside the box: recipient ciphertext, sender ciphertext, the
 * message key wrapped under each, then the sealed payload. All secretboxes
 * reuse the box nonce; each is under a different fresh key.
 */
export function encryptDmLayered(
  text: string,
  peerEdPublicKey: string,
  peerKem: string,
  me: KeyPair,
  myKem: Uint8Array
): EncryptedDm | null {
  const keys = dhKeys(peerEdPublicKey, me.secretKey);
  if (!keys) return null;
  let toPeer: { cipherText: Uint8Array; sharedSecret: Uint8Array };
  let toSelf: { cipherText: Uint8Array; sharedSecret: Uint8Array };
  try {
    toPeer = ml_kem768_x25519.encapsulate(fromBase64(peerKem));
    toSelf = ml_kem768_x25519.encapsulate(myKem);
  } catch {
    return null;
  }
  const nonce = nacl.randomBytes(nacl.box.nonceLength);
  const messageKey = nacl.randomBytes(nacl.secretbox.keyLength);
  const payload: LayeredPayload = { from: me.publicKey, to: peerEdPublicKey, text };
  const parts = [
    toPeer.cipherText,
    toSelf.cipherText,
    nacl.secretbox(messageKey, nonce, toPeer.sharedSecret),
    nacl.secretbox(messageKey, nonce, toSelf.sharedSecret),
    nacl.secretbox(new TextEncoder().encode(JSON.stringify(payload)), nonce, messageKey)
  ];
  const content = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let offset = 0;
  for (const part of parts) {
    content.set(part, offset);
    offset += part.length;
  }
  const box = nacl.box(content, nonce, keys.peerPublic, keys.mySecret);
  return { v: 2, nonce: toBase64(nonce), ciphertext: toBase64(box) };
}

/**
 * Open a layered DM in a conversation with the peer. `sentByMe` picks which
 * wrap of the message key is ours. Returns null when anything fails to
 * authenticate, including identity keys inside that do not match who the
 * server says sent it to whom.
 */
export function decryptDmLayered(
  nonce: string,
  ciphertext: string,
  peerEdPublicKey: string,
  me: KeyPair,
  myKemSecret: Uint8Array,
  sentByMe: boolean
): string | null {
  const keys = dhKeys(peerEdPublicKey, me.secretKey);
  if (!keys) return null;
  try {
    const nonceBytes = fromBase64(nonce);
    const opened = nacl.box.open(fromBase64(ciphertext), nonceBytes, keys.peerPublic, keys.mySecret);
    if (!opened || opened.length <= 2 * KEM_CT + 2 * WRAP) return null;
    const slot = sentByMe ? 1 : 0;
    const secret = ml_kem768_x25519.decapsulate(
      opened.subarray(slot * KEM_CT, (slot + 1) * KEM_CT),
      myKemSecret
    );
    const wrapStart = 2 * KEM_CT + slot * WRAP;
    const messageKey = nacl.secretbox.open(
      opened.subarray(wrapStart, wrapStart + WRAP),
      nonceBytes,
      secret
    );
    if (!messageKey) return null;
    const body = nacl.secretbox.open(opened.subarray(2 * KEM_CT + 2 * WRAP), nonceBytes, messageKey);
    if (!body) return null;
    const payload = JSON.parse(new TextDecoder().decode(body)) as Partial<LayeredPayload>;
    const [from, to] = sentByMe ? [me.publicKey, peerEdPublicKey] : [peerEdPublicKey, me.publicKey];
    if (payload.from !== from || payload.to !== to || typeof payload.text !== 'string') {
      return null;
    }
    return payload.text;
  } catch {
    return null;
  }
}

/** Short fingerprint over both parties' identity keys for out-of-band
 *  comparison. Order-independent, so it reads the same on both ends. */
export function dmFingerprint(keyA: string, keyB: string): string {
  const [first, second] = [keyA, keyB].sort();
  const digest = nacl.hash(new TextEncoder().encode(`${first}|${second}`));
  const hex = [...digest.slice(0, 8)]
    .map((b) => b.toString(16).padStart(2, '0').toUpperCase())
    .join('');
  return hex.replace(/(.{4})(?=.)/g, '$1 ');
}
