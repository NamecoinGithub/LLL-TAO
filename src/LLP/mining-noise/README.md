# Mining Noise v1 transport foundation

This crate implements a certificate-free mining handshake and record codec using
Snow's `Noise_NX_25519_ChaChaPoly_SHA256`. It exposes the same implementation to
both `NODE5` and NexusMiner through `nexus_mining_noise.h`. It is not yet attached
to the live mining sockets; it does not change listener or configuration defaults.
See the [TLS and Noise mining guide](../../../docs/current/mining/encrypted-mining-transports.md)
for requirements, lab setup, and socket integration steps.

The responder loads a dedicated mining identity once with
`nexus_mining_noise_identity_load` and creates each connection with
`nexus_mining_noise_server_from_identity`. The initiator checks a
miner-local pin scoped to the endpoint before sending any LLP data. On Unix,
the credential directory must support syncing: a pin is accepted only after
its directory has been synced, even if another process created it. Without an
independently verified public key, the first Unix connection uses trust on
first use (TOFU) and remains susceptible to active interception. Windows
requires an independently verified public key on every connection because a
pin alone is not guaranteed to survive power loss. A mismatch or storage
error never replaces a key or enables the session. Store credentials in a
private application directory. Identity files that are all-zero or clamp to
the same X25519 scalar are rejected and left untouched. This check does not
establish the entropy of an imported seed; use the library's OS-generated key.

The prologue is the ASCII `Nexus Mining Noise v1` followed by a byte identifying
legacy (`1`) or stateless (`2`) framing. The client and server send 32 and 96
bytes respectively. The server sends a 32-byte ephemeral key, a 32-byte
encrypted static key with its 16-byte tag, and a second 16-byte tag that
authenticates the empty handshake payload. Transport records use a two-byte
big-endian ciphertext length, followed by ciphertext and its 16-byte tag.
Records carry 1-16,384 plaintext bytes; larger LLP frames span records. Noise
manages independent directional keys and counters, so no per-record nonce is
transmitted. Invalid records or failed authentication end the Noise session.
The providers wipe their stored X25519 private keys and both directional
ChaCha20-Poly1305 keys on drop. Snow 0.10.3 still uses non-zeroizing
internal copies in its handshake and key derivation (including checkpoint and
split buffers), so this does not guarantee erasure of every transient copy.

Established sessions own their traffic keys and do not need the identity or
pin files again. Swapping the startup identity for future handshakes does not
reset established sessions. Reconnects with the replacement key require
explicit trust provisioning. A local setup call in the wrong phase returns a
state error without resetting a session; malformed or unauthenticated
records still end the affected session.

Falcon authentication runs after transport establishment. A genesis hash is
reward-routing data only and does not influence transport keys. The live
integration must enforce handshake deadlines, bounded read/write queues, and no
fallback on failure. Enable Noise by default for solo mining only after both
binaries can interoperate with real jobs, submissions, and reconnects. Keep
operator-configured mining TLS, public Tritium P2P, and staking separate.

Run the codec and identity tests with `cargo test --locked`. Build the static
library for the companion C++ interoperability check with `cargo build --locked`.
