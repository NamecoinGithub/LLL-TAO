# Encrypted mining transports: TLS and Noise

| Transport | Status | Server identity |
| --- | --- | --- |
| Native mining TLS | Configurable for isolated lab testing only. Stream handling and sustained mining are not validated for deployment. | A PEM certificate and matching private key; the miner verifies the certificate chain and server name or IP. Optional mutual TLS also verifies miner certificates. |
| Mining Noise v1 | Experimental, opt-in Core listener on native 64-bit Linux. The companion NexusMiner socket integration is still required for live mining. | A persistent X25519 mining key. A verified public key is mandatory on Windows; Unix also supports first-use pinning. No certificates. |

For remote mining today, use a trusted VPN or other authenticated encrypted
tunnel and restrict the mining listener to the trusted network. Do not expose
plaintext mining on an untrusted network. The legacy genesis-derived wrapper
is not a confidential tunnel. Neither TLS nor Noise replaces Falcon mining
authentication or changes reward routing, public P2P, or staking.

## Native TLS: isolated lab setup

**Requirements:** matching TLS-capable LLL-TAO and NexusMiner builds using
OpenSSL 1.1.1 or newer (not the legacy OpenSSL 1.0 build configuration), a
synchronized node with normal mining configuration, and a miner configured
for the intended channel, genesis, and Falcon authentication. Use the
[NexusMiner setup and templates](https://github.com/NamecoinGithub/NexusMiner/tree/MINER/configs)
for those application settings. Use a PEM server certificate chain with a
subject alternative name (SAN) matching the DNS name or IP the miner verifies,
and a matching PEM private key readable only by the node service account.
Use system trust for a publicly trusted certificate or install the private
CA's PEM bundle on the miner.

1. Add these settings to the lab node's `nexus.conf` and restart the node:

   ```ini
   mining=1
   miningssl=1
   miningsslrequired=1
   miningsslcertificate=/absolute/path/server-chain.pem
   miningsslcertificatekey=/absolute/path/server-key.pem
   llpallowip=192.0.2.10:8325
   ```

   `miningsslrequired=1` suppresses both plaintext mining listeners. Restrict
   access to the selected TLS port to lab miners. Replace the example IP in
   `llpallowip` with the miner's IPv4 source address as seen by the node
   (`127.0.0.1` for loopback). Use the selected TLS port in that entry;
   repeat for additional lab miners. The default ports are the same on
   mainnet and testnet:

   | LLP lane | NexusMiner `[wallet] port` (framing) | NexusMiner `[tls] ssl_port` (destination) | Node TLS port override |
   | --- | --- | --- | --- |
   | Legacy | `8323` | `8325` | `mininglegacysslport` |
   | Stateless | `9323` | `9325` | `miningstatelesssslport` |

   If you override a TLS port, change `ssl_port`, not the framing selector.
   Prime and Hash are mining channels, not LLP lanes.
2. In the miner's TOML `.config` file, set the wallet and TLS fields below
   (legacy lane shown). Keep the other template settings appropriate to your
   miner. Start it with `./NexusMiner miner.config`.

   ```toml
   [wallet]
   ip = "mining.example.net"
   port = 8323

   [tls]
   enable_tls = true
   ssl_port = 8325
   tls_verify_peer = true
   tls_ca_cert_path = "/absolute/path/mining-ca.pem"
   tls_server_name = ""
   ```

   An empty `tls_ca_cert_path` uses system trust. An empty `tls_server_name`
   verifies the connected host; if set, the override applies to failover
   endpoints too. Use a TLS-capable miner: older miners may ignore these
   options, which is another reason to disable the plaintext listeners.
3. For **mutual TLS**, set `miningsslclientca=/absolute/path/client-ca.pem`
   on the node and set both `tls_client_cert_path` and `tls_client_key_path`
   in the miner's `[tls]` section. If needed, set `tls_client_key_password`
   there as well. The miner still needs independent trust in the node
   certificate. Restart both sides after updating their configuration.
4. Check the node logs for the expected TLS port and plaintext suppression.
   Confirm that the miner verifies the certificate and receives work after
   Falcon authentication. In the lab, confirm that the wrong CA or server
   name fails without fallback, and that mTLS refuses a missing client
   certificate. A successful TLS handshake alone does not establish that
   the miner can submit work or run reliably. Set node `verbose=3` for TLS
   diagnostics.

## Noise v1: build and exercise the staged tunnel

**Requirements:** matching LLL-TAO and NexusMiner Noise branches, Rust and
Cargo 1.88 or newer, and an existing private directory for each side's
credential files. The standalone interoperability script needs Bash and a
C++17 compiler on Linux or macOS. It does not require OpenSSL certificates,
a running node, or mining hardware.

From a NexusMiner checkout with the companion Noise harness:

```sh
bash scripts/test-mining-noise.sh /absolute/path/to/LLL-TAO
```

This builds the Core static library with the locked dependencies and exercises
both LLP lanes, peer verification, record exchange, fresh sessions using the same
loaded identity, and rejection of a replacement key. It does not open mining
sockets or exercise real jobs. Run the Rust tests separately with
`cargo test --locked --manifest-path src/LLP/mining-noise/Cargo.toml` from the
LLL-TAO checkout.

### Experimental node listener and socket integration

For node-side testing on native 64-bit Linux, build with
`make -f makefile.cli MINING_NOISE=1` and set `mining=1` and `miningnoise=1` in
`nexus.conf`. Noise takes over both configured plaintext mining ports without
a plaintext fallback and cannot be combined with `miningssl`. The node stores
its identity at `mining-noise/identity.key` under its network data directory.
See the [crate README](../../../src/LLP/mining-noise/README.md) for the node
socket tests.

1. **Node startup:** Call `nexus_mining_noise_identity_load` once with a
   persistent key path in a private application directory. On Unix, the key
   must belong to the node account and have no group or other permissions.
   Restrict the directory and inherited ACLs on Windows. Back up the private
   identity securely. Use `nexus_mining_noise_identity_public_key` to
   distribute only the 32-byte public key over a separate authenticated
   channel. File removal or replacement does not affect the running
   listener. At the next startup, a missing file creates a new identity;
   an all-zero seed or one that clamps to the same X25519 scalar is rejected
   and left untouched.
2. **Per connection:** Create a fresh `nexus_mining_noise_server_from_identity`
   session and matching client in the same lane. After the handshake, call
   `nexus_mining_noise_client_pin` with an endpoint-specific pin path in the
   miner's private data directory. On Windows, pass the independently verified
   public key on every connection, even if the pin already exists: a power
   loss can erase a newly stored pin. On Unix, passing that key is recommended;
   otherwise trust on first use cannot prevent active interception on the first
   connection. Do not automatically clear a mismatched pin; verify a deliberate
   key rotation out of band before provisioning the new pin.
3. **Socket handling:** Finish peer verification before sending any LLP
   traffic, then run normal Falcon authentication inside the tunnel. Handle
   partial reads and writes, bound handshake deadlines and I/O queues, and
   close on verification or record failures without falling back to
   plaintext. Apply identity and pin changes to new handshakes only. Let
   established connections continue with their existing traffic keys during
   planned rotation; if compromise is suspected, explicitly disconnect the
   affected sessions instead. Use the
   [crate README and C ABI](../../../src/LLP/mining-noise/README.md) for
   handshake sizes, record limits, and buffer and handle lifetimes.
4. **Before deployment:** Validate both mining lanes with real jobs and
   submissions, reconnects, sustained mining, and failure under backpressure.
   This requires the companion miner's live socket integration; the
   interoperability harness alone does not validate deployment.
