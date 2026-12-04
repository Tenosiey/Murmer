import { describe, expect, it } from 'vitest';
import nacl from 'tweetnacl';
import { decryptDm, decryptDmLayered, dmFingerprint, encryptDm, encryptDmLayered } from './dm-crypto';
import { kemKeysFromSeed } from './pq-keys';
import { seedOf, toBase64 } from './keypair';

/** A fresh Ed25519 identity, the same shape `keypair.ts` persists. */
function identity() {
  const pair = nacl.sign.keyPair();
  return { publicKey: toBase64(pair.publicKey), secretKey: toBase64(pair.secretKey) };
}

const alice = identity();
const bob = identity();
const mallory = identity();

describe('encryptDm / decryptDm', () => {
  it('lets the recipient read what the sender wrote', () => {
    const box = encryptDm('hello bob', bob.publicKey, alice.secretKey);
    expect(box).not.toBeNull();
    expect(decryptDm(box!.nonce, box!.ciphertext, alice.publicKey, bob.secretKey)).toBe(
      'hello bob'
    );
  });

  it('lets the sender re-read their own history', () => {
    // The box secret is symmetric, which is what makes a single stored
    // ciphertext readable by both participants.
    const box = encryptDm('hello bob', bob.publicKey, alice.secretKey);
    expect(decryptDm(box!.nonce, box!.ciphertext, bob.publicKey, alice.secretKey)).toBe(
      'hello bob'
    );
  });

  it('survives a round trip of non-ASCII text', () => {
    const text = 'héllo 🌍 — mit Ümlauten';
    const box = encryptDm(text, bob.publicKey, alice.secretKey);
    expect(decryptDm(box!.nonce, box!.ciphertext, alice.publicKey, bob.secretKey)).toBe(text);
  });

  it('is unreadable to a third party', () => {
    const box = encryptDm('for bob only', bob.publicKey, alice.secretKey);
    expect(decryptDm(box!.nonce, box!.ciphertext, alice.publicKey, mallory.secretKey)).toBeNull();
    expect(decryptDm(box!.nonce, box!.ciphertext, mallory.publicKey, bob.secretKey)).toBeNull();
  });

  it('refuses a tampered ciphertext or nonce', () => {
    const box = encryptDm('transfer 10', bob.publicKey, alice.secretKey)!;

    const bytes = [...atob(box.ciphertext)].map((c) => c.charCodeAt(0));
    bytes[0] ^= 0xff;
    const tampered = toBase64(Uint8Array.from(bytes));
    expect(decryptDm(box.nonce, tampered, alice.publicKey, bob.secretKey)).toBeNull();

    const otherNonce = toBase64(nacl.randomBytes(nacl.box.nonceLength));
    expect(decryptDm(otherNonce, box.ciphertext, alice.publicKey, bob.secretKey)).toBeNull();
  });

  it('uses a fresh nonce for every message', () => {
    const a = encryptDm('same text', bob.publicKey, alice.secretKey)!;
    const b = encryptDm('same text', bob.publicKey, alice.secretKey)!;
    expect(a.nonce).not.toBe(b.nonce);
    expect(a.ciphertext).not.toBe(b.ciphertext);
  });

  it('returns null rather than throwing on an unparseable key', () => {
    // A corrupted binding or a hostile server response must degrade to "cannot
    // encrypt", never to an exception in the middle of rendering.
    expect(encryptDm('hi', 'not base64!!', alice.secretKey)).toBeNull();
    expect(decryptDm('', '', 'not base64!!', alice.secretKey)).toBeNull();
    expect(encryptDm('hi', bob.publicKey, 'not base64!!')).toBeNull();
  });

  it('rejects a well-formed but wrong-length key', () => {
    // `ed2curve.convertPublicKey` does not check its input length: it derives a
    // 32-byte X25519 key from a 0-, 5- or 33-byte Ed25519 "key" just as happily
    // as from a real one. Encrypting to one produces a ciphertext nobody can
    // open, so `dhKeys` has to catch the length itself — otherwise the sender
    // believes the DM went out while the peer sees a permanent
    // decrypt-failure placeholder.
    for (const len of [0, 5, nacl.sign.publicKeyLength - 1, nacl.sign.publicKeyLength + 1]) {
      const key = toBase64(new Uint8Array(len));
      expect(encryptDm('hi', key, alice.secretKey)).toBeNull();
      expect(decryptDm('', '', key, alice.secretKey)).toBeNull();
    }

    for (const len of [0, 32, nacl.sign.secretKeyLength + 1]) {
      const secret = toBase64(new Uint8Array(len));
      expect(encryptDm('hi', bob.publicKey, secret)).toBeNull();
      expect(decryptDm('', '', bob.publicKey, secret)).toBeNull();
    }
  });

  it('returns null rather than throwing on a malformed payload', () => {
    expect(decryptDm('not base64!!', 'also bad', bob.publicKey, alice.secretKey)).toBeNull();
    expect(decryptDm('', '', bob.publicKey, alice.secretKey)).toBeNull();
  });
});

describe('encryptDmLayered / decryptDmLayered', () => {
  const aliceKem = kemKeysFromSeed(seedOf(alice));
  const bobKem = kemKeysFromSeed(seedOf(bob));
  const malloryKem = kemKeysFromSeed(seedOf(mallory));
  const seal = (text: string) =>
    encryptDmLayered(text, bob.publicKey, toBase64(bobKem.publicKey), alice, aliceKem.publicKey)!;

  it('lets the recipient and the sender read it', () => {
    const box = seal('hallo bob 🌍');
    expect(box.v).toBe(2);
    expect(decryptDmLayered(box.nonce, box.ciphertext, alice.publicKey, bob, bobKem.secretKey, false)).toBe(
      'hallo bob 🌍'
    );
    expect(decryptDmLayered(box.nonce, box.ciphertext, bob.publicKey, alice, aliceKem.secretKey, true)).toBe(
      'hallo bob 🌍'
    );
  });

  it('stays shut to the box keys with the wrong X-Wing secret', () => {
    // What a future break of X25519 leaves an attacker holding a database copy.
    const box = seal('secret');
    expect(
      decryptDmLayered(box.nonce, box.ciphertext, alice.publicKey, bob, malloryKem.secretKey, false)
    ).toBeNull();
    expect(decryptDm(box.nonce, box.ciphertext, alice.publicKey, bob.secretKey)).not.toBe('secret');
  });

  it("refuses the sender's own message shown back to them as the peer's", () => {
    // P3-02: with a symmetric box the server could relay Alice's words to
    // Alice as if Bob had said them. The keys inside now say who wrote it.
    const box = seal('I said this');
    expect(
      decryptDmLayered(box.nonce, box.ciphertext, bob.publicKey, alice, aliceKem.secretKey, false)
    ).toBeNull();
  });

  it('is unreadable to a third party and refuses tampering', () => {
    const box = seal('hi');
    expect(
      decryptDmLayered(box.nonce, box.ciphertext, alice.publicKey, mallory, malloryKem.secretKey, false)
    ).toBeNull();
    const bytes = Uint8Array.from(atob(box.ciphertext), (c) => c.charCodeAt(0));
    bytes[bytes.length - 1] ^= 1;
    expect(
      decryptDmLayered(box.nonce, toBase64(bytes), alice.publicKey, bob, bobKem.secretKey, false)
    ).toBeNull();
  });

  it('returns null rather than throwing on a malformed key or payload', () => {
    expect(encryptDmLayered('x', bob.publicKey, 'nope', alice, aliceKem.publicKey)).toBeNull();
    expect(decryptDmLayered('!!', '!!', alice.publicKey, bob, bobKem.secretKey, false)).toBeNull();
  });
});

describe('dmFingerprint', () => {
  it('reads the same on both ends of a conversation', () => {
    // Each side passes its own key first, so an order-dependent digest would
    // make out-of-band comparison useless.
    expect(dmFingerprint(alice.publicKey, bob.publicKey)).toBe(
      dmFingerprint(bob.publicKey, alice.publicKey)
    );
  });

  it('differs for a different pair of keys', () => {
    expect(dmFingerprint(alice.publicKey, bob.publicKey)).not.toBe(
      dmFingerprint(alice.publicKey, mallory.publicKey)
    );
  });

  it('is grouped for reading aloud', () => {
    expect(dmFingerprint(alice.publicKey, bob.publicKey)).toMatch(
      /^[0-9A-F]{4}( [0-9A-F]{4}){3}$/
    );
  });
});
