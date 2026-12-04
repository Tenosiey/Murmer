import { describe, expect, it } from "vitest";
import nacl from "tweetnacl";
import { keyPairFromSeed, seedOf, toBase64 } from "./keypair";
import { pqKeysFromSeed, verifyPqKeys } from "./pq-keys";
import fixture from "../../../murmer_server/tests/fixtures/pq_keys_alice.json";

const alice = keyPairFromSeed(new Uint8Array(32).fill(7));
const mallory = keyPairFromSeed(new Uint8Array(32).fill(9));

describe("pqKeysFromSeed", () => {
  it("derives the same public keys from the same seed", async () => {
    // What makes the existing backups enough to restore these keys.
    const a = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    const b = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    expect(a.bundle.kem).toBe(b.bundle.kem);
    expect(a.bundle.dsa).toBe(b.bundle.dsa);
  });

  it("derives exactly the keys the fixture pins", async () => {
    // The fixture the server tests use, written by this module for the seed
    // `signing_key("alice")` uses there. A changed HKDF label or keygen
    // breaks this, and with it every key restored from an existing backup.
    const seed = new Uint8Array(32);
    seed.set(new TextEncoder().encode("alice"));
    const kp = keyPairFromSeed(seed);
    const { bundle } = await pqKeysFromSeed(seed, kp.secretKey);
    expect(bundle.kem).toBe(fixture.kem);
    expect(bundle.dsa).toBe(fixture.dsa);
    expect(verifyPqKeys(fixture, kp.publicKey)).toEqual(fixture);
  });

  it("derives different keys for a different seed", async () => {
    const a = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    const m = await pqKeysFromSeed(seedOf(mallory), mallory.secretKey);
    expect(a.bundle.kem).not.toBe(m.bundle.kem);
    expect(a.bundle.dsa).not.toBe(m.bundle.dsa);
  });
});

describe("verifyPqKeys", () => {
  it("accepts a bundle signed by the identity key", async () => {
    const { bundle } = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    expect(verifyPqKeys(bundle, alice.publicKey)).toEqual(bundle);
  });

  it("rejects a bundle presented under another identity", async () => {
    // A server handing out its own bundle for Alice must also swap her
    // identity key, which the pin in peerKeys.ts catches.
    const { bundle } = await pqKeysFromSeed(seedOf(mallory), mallory.secretKey);
    expect(verifyPqKeys(bundle, alice.publicKey)).toBeNull();
  });

  it("rejects a swapped KEM key even with a valid Ed25519 signature elsewhere", async () => {
    const { bundle } = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    const other = await pqKeysFromSeed(seedOf(mallory), mallory.secretKey);
    expect(
      verifyPqKeys({ ...bundle, kem: other.bundle.kem }, alice.publicKey),
    ).toBeNull();
  });

  it("rejects a bundle whose ML-DSA signature does not verify", async () => {
    // The Ed25519 signature alone would let anyone publish a key they do not hold.
    const { bundle } = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    const other = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    const sig = Uint8Array.from(atob(other.bundle.pqSig), (c) =>
      c.charCodeAt(0),
    );
    sig[0] ^= 1;
    expect(
      verifyPqKeys({ ...bundle, pqSig: toBase64(sig) }, alice.publicKey),
    ).toBeNull();
  });

  it("rejects unknown versions and malformed input", async () => {
    const { bundle } = await pqKeysFromSeed(seedOf(alice), alice.secretKey);
    expect(verifyPqKeys({ ...bundle, v: 2 }, alice.publicKey)).toBeNull();
    expect(
      verifyPqKeys({ ...bundle, kem: "not base64!" }, alice.publicKey),
    ).toBeNull();
    expect(verifyPqKeys(null, alice.publicKey)).toBeNull();
    expect(verifyPqKeys("bundle", alice.publicKey)).toBeNull();
    expect(verifyPqKeys(bundle, toBase64(nacl.randomBytes(5)))).toBeNull();
  });
});
