# Mining Noise v1 transport foundation

This crate implements a certificate-free mining handshake and record codec using
Snow's `Noise_NX_25519_ChaChaPoly_SHA256`. It exposes the same implementation to
both `NODE5` and NexusMiner through `nexus_mining_noise.h`.

The node's experimental listener is available with a native 64-bit Linux
build: `make -f makefile.cli MINING_NOISE=1` (Rust 1.88 or later). Set `mining=1`
and `miningnoise=1` on a test node; both configured mining lanes then require
Noise instead of plaintext. The node stores its identity under
`mining-noise/identity.key` inside its network data directory. `miningssl` and
`miningnoise` are mutually exclusive. There is no plaintext fallback. The
live NexusMiner connection still needs the companion socket integration.

The node caps socket waits at 250 ms in Noise mode, even with a longer or
indefinite `miningwait`, so it can check the five-second handshake deadline.
After the handshake, incomplete records fall under the 30-second partial-packet
watchdog; receiving more record bytes resets the stall timer.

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
reward-routing data only and does not influence transport keys. The node consumes
fragments on the existing data thread, allows five seconds for the client hello,
and queues encrypted output through the ordinary TCP send buffer
after accounting for record overhead against the connection's configured send
limit (`maxsendbuffer` before Falcon authentication, `miningmaxsendbuffer` after).
Enable Noise by default for solo mining only after both binaries can
interoperate with real jobs, submissions, and reconnects. Keep
operator-configured mining TLS, public Tritium P2P, and staking separate.

Run the codec and identity tests with `cargo test --locked`. Build the static
library for the companion C++ interoperability check with `cargo build --locked`.
Run the node socket helper check from the repository root with
`make -f makefile.cli MINING_NOISE=1 test-mining-noise-socket`.
For the socket and data-thread integration tests, use a clean checkout or
clean build, compile with `make -f makefile.cli UNIT_TESTS=1 MINING_NOISE=1`,
then run `test_home="$(mktemp -d)" && HOME="$test_home" ./nexus '[noise]'`.
Use a fresh isolated HOME for each run; unit-test bootstrap recursively clears its data directory.
