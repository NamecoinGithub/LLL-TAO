use crate::{dh, Error, KEY_BYTES};
use snow::resolvers::CryptoResolver;
use snow::types::Random;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

fn read_key(path: &Path) -> io::Result<Zeroizing<[u8; KEY_BYTES]>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != KEY_BYTES as u64 {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
    }

    let mut bytes = Zeroizing::new([0; KEY_BYTES]);
    (&file).read_exact(bytes.as_mut())?;
    Ok(bytes)
}

fn load_or_create(
    path: &Path,
    create: impl FnOnce() -> Result<Zeroizing<[u8; KEY_BYTES]>, Error>,
) -> Result<(Zeroizing<[u8; KEY_BYTES]>, bool), Error> {
    let parent = path.parent().ok_or(Error::Storage)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let result = match read_key(path) {
        Ok(bytes) => (bytes, false),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let bytes = create()?;
            let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
            temp.write_all(bytes.as_ref()).map_err(|_| Error::Storage)?;
            temp.as_file().sync_all().map_err(|_| Error::Storage)?;

            // A concurrent first use must see the winner, never replace it.
            match temp.persist_noclobber(path) {
                Ok(_) => (bytes, true),
                Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => {
                    (read_key(path).map_err(|_| Error::Storage)?, false)
                }
                Err(_) => return Err(Error::Storage),
            }
        }
        Err(_) => return Err(Error::Storage),
    };

    // Even a successfully read key may have just been published by another process.
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|_| Error::Storage)?;
    Ok(result)
}

/// One listener-owned identity, loaded once and shared by its server sessions.
pub struct ServerIdentity {
    private: Zeroizing<[u8; KEY_BYTES]>,
    public: [u8; KEY_BYTES],
}

impl ServerIdentity {
    /// Load at listener startup, before accepting connections. Use a private
    /// data directory (including private inherited ACLs on Windows).
    /// Existing unreadable keys are not replaced.
    pub fn load_or_create(path: &Path) -> Result<Self, Error> {
        let (private, _) = load_or_create(path, || {
            let mut key = Zeroizing::new([0; KEY_BYTES]);
            let mut rng = dh::MiningResolver.resolve_rng().ok_or(Error::Crypto)?;
            Random::try_fill_bytes(rng.as_mut(), key.as_mut())?;
            Ok(key)
        })?;
        let public = dh::public_key(&private);
        Ok(Self { private, public })
    }

    pub fn public_key(&self) -> &[u8; KEY_BYTES] {
        &self.public
    }

    pub(crate) fn private_key(&self) -> &[u8; KEY_BYTES] {
        &self.private
    }
}

/// `path` is an endpoint-scoped pin in the miner's private data directory.
/// A supplied, independently verified key is checked before a pin can be made.
/// Returns true only on the first successful pin.
pub fn verify_or_pin_server(
    path: &Path,
    received: &[u8; KEY_BYTES],
    required: Option<&[u8; KEY_BYTES]>,
) -> Result<bool, Error> {
    if required.is_some_and(|key| !bool::from(key.ct_eq(received))) {
        return Err(Error::IdentityMismatch);
    }
    let (pinned, first) = load_or_create(path, || Ok(Zeroizing::new(*received)))?;
    if !bool::from(pinned.ct_eq(received)) {
        return Err(Error::IdentityMismatch);
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_creation_keeps_the_published_pin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.pin");
        let winner = [1; KEY_BYTES];
        let (pin, first) = load_or_create(&path, || {
            let mut file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            file.write_all(&winner).unwrap();
            file.as_file().sync_all().unwrap();
            file.persist_noclobber(&path).unwrap();
            Ok(Zeroizing::new([2; KEY_BYTES]))
        })
        .unwrap();

        assert!(!first);
        assert_eq!(*pin, winner);
        assert_eq!(verify_or_pin_server(&path, &winner, None), Ok(false));
    }
}
