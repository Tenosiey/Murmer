import { describe, expect, it } from 'vitest';
import nacl from 'tweetnacl';
import { ml_dsa65 } from '@noble/post-quantum/ml-dsa.js';
import { fromBase64, keyPairFromSeed, seedOf, toBase64 } from './keypair';
import { pqKeysFromSeed, pqSign, verifyPqKeys } from './pq-keys';
import fixture from '../../../murmer_server/tests/fixtures/pq_keys_alice.json';

const alice = keyPairFromSeed(new Uint8Array(32).fill(7));
const mallory = keyPairFromSeed(new Uint8Array(32).fill(9));
const aliceBundle = pqKeysFromSeed(seedOf(alice), alice.secretKey);
const malloryBundle = pqKeysFromSeed(seedOf(mallory), mallory.secretKey);

describe('pqKeysFromSeed', () => {
  it('derives the same public keys from the same seed', () => {
    // What makes the existing backups enough to restore these keys.
    const again = pqKeysFromSeed(seedOf(alice), alice.secretKey);
    expect(again.kem).toBe(aliceBundle.kem);
    expect(again.dsa).toBe(aliceBundle.dsa);
  });

  it('derives exactly the keys the fixture pins', () => {
    // The fixture the server tests use, written by this module for the seed
    // `signing_key("alice")` uses there. A changed HKDF label or keygen
    // breaks this, and with it every key restored from an existing backup.
    const seed = new Uint8Array(32);
    seed.set(new TextEncoder().encode('alice'));
    const kp = keyPairFromSeed(seed);
    const bundle = pqKeysFromSeed(seed, kp.secretKey);
    expect(bundle.kem).toBe(fixture.kem);
    expect(bundle.dsa).toBe(fixture.dsa);
    expect(verifyPqKeys(fixture, kp.publicKey)).toEqual(fixture);
  });

  it('derives different keys for a different seed', () => {
    expect(aliceBundle.kem).not.toBe(malloryBundle.kem);
    expect(aliceBundle.dsa).not.toBe(malloryBundle.dsa);
  });
});

describe('verifyPqKeys', () => {
  it('accepts a bundle signed by the identity key', () => {
    expect(verifyPqKeys(aliceBundle, alice.publicKey)).toEqual(aliceBundle);
  });

  it('rejects a bundle presented under another identity', () => {
    // A server handing out its own bundle for Alice must also swap her
    // identity key, which the pin in peerKeys.ts catches.
    expect(verifyPqKeys(malloryBundle, alice.publicKey)).toBeNull();
  });

  it('rejects a swapped KEM key', () => {
    expect(verifyPqKeys({ ...aliceBundle, kem: malloryBundle.kem }, alice.publicKey)).toBeNull();
  });

  it('rejects a bundle whose ML-DSA signature does not verify', () => {
    // The Ed25519 signature alone would let anyone publish a key they do not hold.
    const sig = Uint8Array.from(atob(aliceBundle.pqSig), (c) => c.charCodeAt(0));
    sig[0] ^= 1;
    expect(verifyPqKeys({ ...aliceBundle, pqSig: toBase64(sig) }, alice.publicKey)).toBeNull();
  });

  it('rejects unknown versions and malformed input', () => {
    expect(verifyPqKeys({ ...aliceBundle, v: 2 }, alice.publicKey)).toBeNull();
    expect(verifyPqKeys({ ...aliceBundle, kem: 'not base64!' }, alice.publicKey)).toBeNull();
    expect(verifyPqKeys(null, alice.publicKey)).toBeNull();
    expect(verifyPqKeys('bundle', alice.publicKey)).toBeNull();
    expect(verifyPqKeys(aliceBundle, toBase64(nacl.randomBytes(5)))).toBeNull();
  });
});

describe('pqSign', () => {
  it('signs with the key the bundle publishes', () => {
    const message = new TextEncoder().encode('presence:abc');
    const signature = fromBase64(pqSign(seedOf(alice), 'presence:abc'));
    expect(ml_dsa65.verify(signature, message, fromBase64(aliceBundle.dsa))).toBe(true);
    expect(ml_dsa65.verify(signature, message, fromBase64(malloryBundle.dsa))).toBe(false);
  });
});

