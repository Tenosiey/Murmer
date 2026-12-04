/*
  Post-quantum public keys, published beside the Ed25519 identity.

  Every Murmer key in use today rests on Curve25519: the Ed25519 identity,
  and the X25519 keys DMs and channel-key wraps are sealed to. A database
  copy taken now holds every ciphertext and every public key, so a future
  break of Curve25519 opens all of it at once ("harvest now, decrypt later").
  This module is the first step away from that: each identity also owns

  - an X-Wing key (ML-KEM-768 + X25519, draft-connolly-cfrg-xwing-kem),
    which later sealing code encapsulates to; hybrid, so it holds as long as
    either half does — the lattice schemes are young enough to hedge;
  - an ML-DSA-65 key, the post-quantum identity that has to be bound to the
    account *while Ed25519 still holds*: once it is broken, anyone could bind
    their own.

  Both are derived from the identity seed with HKDF, so the recovery file and
  the BIP39 phrase restore them unchanged — those formats are a promise to
  anyone holding a backup (agents/skills/crypto-changes.md). Shor on the
  Ed25519 public key yields the secret scalar, which is a hash of the seed,
  not the seed itself, so the derived keys outlive a broken Ed25519.

  The bundle is signed by both keys over one domain-separated message. A
  client verifies the Ed25519 signature against the identity key it already
  pinned in stores/peerKeys.ts, which pins the bundle along with it: a server
  cannot hand out a bundle of its own without also swapping the identity key,
  which the pin catches. The version is inside the signed message so the next
  algorithm change is a new `v`, not a new protocol.
*/
import nacl from "tweetnacl";
import { ml_kem768_x25519 } from "@noble/post-quantum/hybrid.js";
import { ml_dsa65 } from "@noble/post-quantum/ml-dsa.js";
import { fromBase64, toBase64 } from "./keypair";

export const PQ_KEYS_VERSION = 1;

/** What the server stores and hands out; every field is base64 except `v`. */
export interface PqKeyBundle {
  v: number;
  /** X-Wing public key, 1216 bytes. */
  kem: string;
  /** ML-DSA-65 public key, 1952 bytes. */
  dsa: string;
  /** Ed25519 signature by the identity key over `pqKeysMessage`. */
  edSig: string;
  /** ML-DSA-65 signature over the same message, proving the key is held. */
  pqSig: string;
}

export interface PqSecretKeys {
  kemSecret: Uint8Array;
  dsaSecret: Uint8Array;
}

const encoder = new TextEncoder();

/** The exact bytes both signatures cover; mirrored in the server's auth.rs. */
export function pqKeysMessage(v: number, kem: string, dsa: string): Uint8Array {
  return encoder.encode(`murmer-pq-keys:v${v}:${kem}:${dsa}`);
}

/** 32 bytes for one purpose, from the identity seed. The info string is the
 *  domain separation: a new purpose or version gets a new string, never a
 *  reuse of an existing one, or two keys would share their secret. */
async function derive(seed: Uint8Array, info: string): Promise<Uint8Array> {
  const material = await crypto.subtle.importKey(
    "raw",
    new Uint8Array(seed),
    "HKDF",
    false,
    ["deriveBits"],
  );
  const bits = await crypto.subtle.deriveBits(
    {
      name: "HKDF",
      hash: "SHA-256",
      salt: new Uint8Array(0),
      info: encoder.encode(info),
    },
    material,
    256,
  );
  return new Uint8Array(bits);
}

/**
 * The post-quantum keys a seed produces, with the signed public bundle.
 * Deterministic in the keys (the same seed is the same bundle on every
 * server); the ML-DSA signature is hedged, so it differs between calls.
 */
export async function pqKeysFromSeed(
  seed: Uint8Array,
  edSecretKey: string,
): Promise<{ bundle: PqKeyBundle; secrets: PqSecretKeys }> {
  const kemPair = ml_kem768_x25519.keygen(
    await derive(seed, "murmer/x-wing/v1"),
  );
  const dsaPair = ml_dsa65.keygen(await derive(seed, "murmer/ml-dsa-65/v1"));
  const kem = toBase64(kemPair.publicKey);
  const dsa = toBase64(dsaPair.publicKey);
  const message = pqKeysMessage(PQ_KEYS_VERSION, kem, dsa);
  return {
    bundle: {
      v: PQ_KEYS_VERSION,
      kem,
      dsa,
      edSig: toBase64(nacl.sign.detached(message, fromBase64(edSecretKey))),
      pqSig: toBase64(ml_dsa65.sign(message, dsaPair.secretKey)),
    },
    secrets: { kemSecret: kemPair.secretKey, dsaSecret: dsaPair.secretKey },
  };
}

function bytes(value: unknown, length: number): Uint8Array | null {
  if (typeof value !== "string") return null;
  try {
    const decoded = fromBase64(value);
    return decoded.length === length ? decoded : null;
  } catch {
    return null;
  }
}

/**
 * Parse an untrusted bundle and check both signatures against the peer's
 * identity key. Returns null for anything that does not verify — including a
 * version this client does not know — so callers fall back to the classical
 * keys rather than seal to something unproven.
 */
export function verifyPqKeys(
  raw: unknown,
  edPublicKey: string,
): PqKeyBundle | null {
  if (typeof raw !== "object" || raw === null) return null;
  const b = raw as Record<string, unknown>;
  if (b.v !== PQ_KEYS_VERSION) return null;
  const kem = bytes(b.kem, ml_kem768_x25519.lengths.publicKey!);
  const dsa = bytes(b.dsa, ml_dsa65.lengths.publicKey!);
  const edSig = bytes(b.edSig, nacl.sign.signatureLength);
  const pqSig = bytes(b.pqSig, ml_dsa65.lengths.signature!);
  const edKey = bytes(edPublicKey, nacl.sign.publicKeyLength);
  if (!kem || !dsa || !edSig || !pqSig || !edKey) return null;
  const message = pqKeysMessage(
    PQ_KEYS_VERSION,
    b.kem as string,
    b.dsa as string,
  );
  if (!nacl.sign.detached.verify(message, edSig, edKey)) return null;
  if (!ml_dsa65.verify(pqSig, message, dsa)) return null;
  return {
    v: PQ_KEYS_VERSION,
    kem: b.kem as string,
    dsa: b.dsa as string,
    edSig: b.edSig as string,
    pqSig: b.pqSig as string,
  };
}
