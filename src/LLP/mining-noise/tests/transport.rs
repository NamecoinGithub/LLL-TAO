use nexus_mining_noise::{
    verify_or_pin_server, EncryptedPacketSizes as Sizes, Error, Lane, MiningNoise, ServerIdentity,
    KEY_BYTES,
};
use std::fs;

fn handshake(lane: Lane, identity: &ServerIdentity) -> (MiningNoise, MiningNoise, [u8; KEY_BYTES]) {
    let mut client = MiningNoise::client(lane).unwrap();
    let mut server = MiningNoise::server(lane, identity).unwrap();
    let hello = client.client_hello().unwrap();
    let reply = server.server_hello(&hello).unwrap();
    let peer = client.client_finish(&reply).unwrap();
    (client, server, peer)
}

#[test]
fn nx_responder_requires_the_empty_payload_tag() {
    let dir = tempfile::tempdir().unwrap();
    let identity = ServerIdentity::load_or_create(&dir.path().join("node.key")).unwrap();

    let exchange = || {
        let mut client = MiningNoise::client(Lane::Legacy).unwrap();
        let mut server = MiningNoise::server(Lane::Legacy, &identity).unwrap();
        let reply = server
            .server_hello(&client.client_hello().unwrap())
            .unwrap();
        assert_eq!(reply.len(), 96);
        (client, reply)
    };

    let (mut client, reply) = exchange();
    assert_eq!(client.client_finish(&reply), Ok(*identity.public_key()));

    let (mut client, reply) = exchange();
    assert_eq!(client.client_finish(&reply[..80]), Err(Error::RecordSize));

    let (mut client, mut reply) = exchange();
    reply[95] ^= 1;
    assert_eq!(client.client_finish(&reply), Err(Error::Crypto));
}

#[test]
fn persistent_identity_does_not_make_session_keys_shared() {
    let state = tempfile::tempdir().unwrap();
    let identity = state.path().join("mining.key");
    let pin = state.path().join("node.pin");
    let first_key = ServerIdentity::load_or_create(&identity).unwrap();
    let after_restart = ServerIdentity::load_or_create(&identity).unwrap();
    assert_eq!(first_key.public_key(), after_restart.public_key());

    let (mut client, mut server, peer) = handshake(Lane::Legacy, &first_key);
    let (mut second, mut second_server, second_peer) = handshake(Lane::Legacy, &after_restart);
    assert_eq!(&peer, first_key.public_key());
    assert_eq!(peer, second_peer);
    let mut record = [0; Sizes::MAX_RECORD];
    let same_genesis = [0xa1; 32];
    assert_eq!(client.seal(&same_genesis, &mut record), Err(Error::State));
    let required = cfg!(windows).then_some(first_key.public_key());
    assert!(verify_or_pin_server(&pin, &peer, required).unwrap());
    client.trust_server(&peer).unwrap();
    assert!(!verify_or_pin_server(&pin, &second_peer, required).unwrap());
    second.trust_server(&peer).unwrap();

    let mut other_record = [0; Sizes::MAX_RECORD];
    let n = client.seal(&same_genesis, &mut record).unwrap();
    assert_eq!(n, same_genesis.len() + Sizes::TAG + Sizes::PREFIX);
    assert_eq!(second.seal(&same_genesis, &mut other_record).unwrap(), n);
    assert_ne!(&record[..n], &other_record[..n]);

    let mut plain = [0; Sizes::MAX_PLAINTEXT];
    assert_eq!(
        server.open(&record[..n], &mut plain).unwrap(),
        same_genesis.len()
    );
    assert_eq!(&plain[..same_genesis.len()], &same_genesis);
    assert_eq!(
        second_server.open(&record[..n], &mut plain),
        Err(Error::Crypto)
    );

    let payload = vec![0x28; Sizes::MAX_PLAINTEXT];
    let size = server.seal(&payload, &mut record).unwrap();
    assert_eq!(size, Sizes::MAX_RECORD);
    assert_eq!(
        client.open(&record[..size], &mut plain).unwrap(),
        payload.len()
    );
    assert_eq!(plain.as_slice(), payload);
}

#[test]
fn pin_mismatch_and_unreadable_identity_are_not_overwritten() {
    let state = tempfile::tempdir().unwrap();
    let identity = state.path().join("mining.key");
    let pin = state.path().join("node.pin");
    let key = ServerIdentity::load_or_create(&identity).unwrap();
    let replacement = ServerIdentity::load_or_create(&state.path().join("other.key")).unwrap();
    let (_, _, peer) = handshake(Lane::Stateless, &key);
    let (mut client, _, other) = handshake(Lane::Stateless, &replacement);
    assert_eq!(
        verify_or_pin_server(&pin, &other, Some(&peer)),
        Err(Error::IdentityMismatch)
    );
    assert!(!pin.exists());
    assert!(verify_or_pin_server(&pin, &peer, Some(&peer)).unwrap());
    assert_eq!(
        verify_or_pin_server(&pin, &other, Some(&other)),
        Err(Error::IdentityMismatch)
    );
    assert_eq!(fs::read(&pin).unwrap(), peer);
    assert_eq!(client.trust_server(&peer), Err(Error::IdentityMismatch));
    assert_eq!(client.trust_server(&other), Err(Error::State));

    fs::write(&identity, b"broken").unwrap();
    assert!(matches!(
        ServerIdentity::load_or_create(&identity),
        Err(Error::Storage)
    ));
    assert_eq!(fs::read(&identity).unwrap(), b"broken");
}

#[test]
fn tampering_replays_and_cross_lane_handshakes_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let key = ServerIdentity::load_or_create(&dir.path().join("node.key")).unwrap();
    let mut client = MiningNoise::client(Lane::Legacy).unwrap();
    let mut server = MiningNoise::server(Lane::Stateless, &key).unwrap();
    let reply = server
        .server_hello(&client.client_hello().unwrap())
        .unwrap();
    assert_eq!(client.client_finish(&reply), Err(Error::Crypto));

    for tamper in [false, true] {
        let (mut client, mut server, peer) = handshake(Lane::Stateless, &key);
        client.trust_server(&peer).unwrap();
        let mut record = [0; 20];
        let n = client.seal(b"LL", &mut record).unwrap();
        let mut out = [0; 2];
        if tamper {
            record[n - 1] ^= 1;
        } else {
            assert_eq!(server.open(&record[..n], &mut out), Ok(2));
            assert_eq!(&out, b"LL");
        }
        assert_eq!(server.open(&record[..n], &mut out), Err(Error::Crypto));
        assert_eq!(server.open(&record[..n], &mut out), Err(Error::State));
    }

    let (mut client, mut server, peer) = handshake(Lane::Legacy, &key);
    client.trust_server(&peer).unwrap();
    let mut record = [0; 20];
    let n = client.seal(b"LL", &mut record).unwrap();
    assert_eq!(
        server.open(&record[..n - 1], &mut [0; 2]),
        Err(Error::RecordSize)
    );
    assert_eq!(server.open(&record[..n], &mut [0; 2]), Err(Error::State));
    assert_eq!(Sizes::record_size([0, 16]), Err(Error::RecordSize));
    assert_eq!(Sizes::record_size([255, 255]), Err(Error::RecordSize));
}
