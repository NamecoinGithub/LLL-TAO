# Mining Noise v1 transport foundation

This crate implements a certificate-free mining handshake and record codec using
Snow's `Noise_NX_25519_ChaChaPoly_SHA256`. It exposes the same implementation to
both `NODE5` and NexusMiner through `nexus_mining_noise.h`. It is not yet attached
to the live mining sockets; it does not change listener or configuration defaults.

The responder retains a dedicated mining identity. The initiator checks a
miner-local pin scoped to the endpoint before sending any LLP data. An optional
independently verified public key can protect first contact; otherwise the first
connection uses trust on first use (TOFU) and remains susceptible to active
interception. A mismatch or storage error never replaces a key or enables the
session. The caller must put its files in a private application directory.

The prologue is the ASCII `Nexus Mining Noise v1` followed by a byte identifying
legacy (`1`) or stateless (`2`) framing. The client and server send 32 and 96
bytes respectively, with no handshake payload. Transport records use a two-byte
big-endian ciphertext length, followed by ciphertext and its 16-byte tag.
Records carry 1-16,384 plaintext bytes; larger LLP frames span records. Noise
manages independent directional keys and counters, so no per-record nonce is
transmitted. Invalid records or failed authentication end the Noise session.

Falcon authentication runs after transport establishment. A genesis hash is
reward-routing data only and does not influence transport keys. The live
integration must enforce handshake deadlines, bounded read/write queues, and no
fallback on failure. Enable Noise by default for solo mining only after both
binaries can interoperate with real jobs, submissions, and reconnects. Keep
operator-configured mining TLS, public Tritium P2P, and staking separate.

Run the codec and identity tests with `cargo test --locked`. Build the static
library for the companion C++ interoperability check with `cargo build --locked`.
