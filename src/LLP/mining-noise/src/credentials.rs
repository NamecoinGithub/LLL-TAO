use crate::{Error, MiningNoise, KEY_BYTES};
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
    match read_key(path) {
        Ok(bytes) => return Ok((bytes, false)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (),
        Err(_) => return Err(Error::Storage),
    }

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or(Error::Storage)?;
    let bytes = create()?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
    temp.write_all(bytes.as_ref()).map_err(|_| Error::Storage)?;
    temp.as_file().sync_all().map_err(|_| Error::Storage)?;

    // A concurrent first use must see the winner, never replace it.
    match temp.persist_noclobber(path) {
        Ok(_) => {
            #[cfg(unix)]
            std::fs::File::open(parent)
                .and_then(|dir| dir.sync_all())
                .map_err(|_| Error::Storage)?;
            Ok((bytes, true))
        }
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => read_key(path)
            .map(|key| (key, false))
            .map_err(|_| Error::Storage),
        Err(_) => Err(Error::Storage),
    }
}

/// The caller supplies a file within its private data directory (including
/// private inherited ACLs on Windows). Existing unreadable keys are not replaced.
pub fn load_or_create_server_key(path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>, Error> {
    let (key, _) = load_or_create(path, || {
        let generated = MiningNoise::generate_server_key()?;
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        if generated.len() != KEY_BYTES {
            return Err(Error::Crypto);
        }
        key.copy_from_slice(generated.as_slice());
        Ok(key)
    })?;
    Ok(key)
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
