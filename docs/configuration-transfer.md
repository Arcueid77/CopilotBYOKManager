# Encrypted configuration transfer

On the current desktop source build, open **About → Configuration transfer**. Export selected providers into a `.cbmb` file. The export dialog offers API keys individually and can include presets whose providers and selected models are present. On the destination computer, enter the passphrase, choose the file and review each provider before confirming.

Matching uses the normalized provider name. The review defaults to keeping local entries. A single match can be replaced explicitly. A local key can stay in use when the incoming endpoint, protocol, provider type and headers match its destination. A different destination requires the bundled key if the local provider has a key. Presets are imported when all their providers are selected and their names are available. Rebind the presets to the destination computer's app instances from **Providers → Deployment presets**.

## Bundle contents

The native serializer accepts only managed provider settings, enabled flags, model metadata and capabilities, local-independent preset relationships and opted-in provider API keys. It removes machine-specific target IDs, runtime metadata, ownership and credential references. Headers are limited to key placeholders and recognized version or content negotiation values. Query parameters are limited to a single dated `api-version`. The export result reports omitted headers, queries and presets. Client account credentials, authentication stores, usage and conversations stay in their original applications.

## File format and state commit

Version 1 uses a fixed header, a random 128-bit salt and a random 96-bit nonce. Rust derives a 256-bit key with Argon2id v19 at 64 MiB, three passes and one lane, then authenticates the header and encrypts the bounded payload with AES-256-GCM. The native operating system dialog chooses the local file. A new export cannot replace an existing file. The encrypted file limit is 8 MiB.

`argon2` 0.5.3 provides the standard memory-hard derivation. `ring` 0.17.14 reuses the existing locked TLS crypto backend for authenticated encryption and randomness. `zeroize` 1.9.0 clears the native passphrase, derived key and plaintext buffers where owned by the transfer. All versions are recorded in `Cargo.lock`. [Argon2 specification](https://www.rfc-editor.org/rfc/rfc9106.html) · [RustCrypto Argon2](https://docs.rs/argon2/0.5.3/argon2/) · [ring AEAD](https://docs.rs/ring/0.17.14/ring/aead/)

The only active review is native-held, expires after ten minutes and is consumed once. Apply checks the state revision under the normal write lease and saves providers and presets in one state replacement. Newly imported keys are staged under fresh, Connection-scoped system credential references. A failed state commit conditionally deletes those staged keys, leaving existing active keys intact. After successful replacement, cleanup checks the old key before deletion and reports any retained entries. Version 2 state files with legacy provider references remain readable. A process stopped during staging can leave an unused credential entry in the system store. Ordinary app deployment is a separate reviewed action.
