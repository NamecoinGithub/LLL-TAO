#![deny(unsafe_op_in_unsafe_fn)]

use crate::{
    load_or_create_server_key, verify_or_pin_server, EncryptedPacketSizes as Sizes, Error, Lane,
    MiningNoise, KEY_BYTES,
};
use std::ffi::{c_char, CStr};
use std::path::Path;
use zeroize::Zeroizing;

type Identity = Zeroizing<[u8; KEY_BYTES]>;

const ARGUMENT: i32 = -1;

fn status(error: Error) -> i32 {
    match error {
        Error::State => -2,
        Error::RecordSize => -3,
        Error::IdentityMismatch => -4,
        Error::Crypto => -5,
        Error::Storage => -6,
    }
}

fn lane(value: u8) -> Option<Lane> {
    match value {
        1 => Some(Lane::Legacy),
        2 => Some(Lane::Stateless),
        _ => None,
    }
}

unsafe fn path<'a>(value: *const c_char) -> Option<&'a Path> {
    if value.is_null() {
        return None;
    }
    let value = unsafe { CStr::from_ptr(value) }.to_str().ok()?;
    if value.is_empty() {
        return None;
    }
    Some(Path::new(value))
}

unsafe fn create(out: *mut *mut MiningNoise, session: Result<MiningNoise, Error>) -> i32 {
    match session {
        Ok(session) => {
            unsafe { out.write(Box::into_raw(Box::new(session))) };
            0
        }
        Err(err) => status(err),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_client(value: u8, out: *mut *mut MiningNoise) -> i32 {
    if out.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(std::ptr::null_mut()) };
    let Some(lane) = lane(value) else {
        return ARGUMENT;
    };
    unsafe { create(out, MiningNoise::client(lane)) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_server(
    value: u8,
    key_file: *const c_char,
    out: *mut *mut MiningNoise,
) -> i32 {
    if out.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(std::ptr::null_mut()) };
    let (Some(lane), Some(path)) = (lane(value), unsafe { path(key_file) }) else {
        return ARGUMENT;
    };
    let session = load_or_create_server_key(path).and_then(|key| MiningNoise::server(lane, &key));
    unsafe { create(out, session) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_free(noise: *mut MiningNoise) {
    if !noise.is_null() {
        drop(unsafe { Box::from_raw(noise) });
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_load_identity(
    key_file: *const c_char,
    out: *mut *mut Identity,
) -> i32 {
    if out.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(std::ptr::null_mut()) };
    let Some(path) = (unsafe { path(key_file) }) else {
        return ARGUMENT;
    };
    match load_or_create_server_key(path) {
        Ok(key) => {
            unsafe { out.write(Box::into_raw(Box::new(key))) };
            0
        }
        Err(err) => status(err),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_free_identity(identity: *mut Identity) {
    if !identity.is_null() {
        drop(unsafe { Box::from_raw(identity) });
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_responder(
    value: u8,
    identity: *const Identity,
    out: *mut *mut MiningNoise,
) -> i32 {
    if out.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(std::ptr::null_mut()) };
    let (Some(lane), Some(key)) = (lane(value), unsafe { identity.as_ref() }) else {
        return ARGUMENT;
    };
    unsafe { create(out, MiningNoise::server(lane, key)) }
}

unsafe fn copy<const N: usize>(result: Result<[u8; N], Error>, out: *mut [u8; N]) -> i32 {
    match result {
        Ok(bytes) => {
            unsafe { out.write(bytes) };
            N as i32
        }
        Err(err) => status(err),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_client_hello(
    noise: *mut MiningNoise,
    out: *mut [u8; Sizes::CLIENT_HELLO],
) -> i32 {
    let Some(noise) = (unsafe { noise.as_mut() }).filter(|_| !out.is_null()) else {
        return ARGUMENT;
    };
    unsafe { copy(noise.client_hello(), out) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_server_hello(
    noise: *mut MiningNoise,
    hello: *const [u8; Sizes::CLIENT_HELLO],
    out: *mut [u8; Sizes::SERVER_HELLO],
) -> i32 {
    let (Some(noise), Some(hello), false) = (
        unsafe { noise.as_mut() },
        unsafe { hello.as_ref() },
        out.is_null(),
    ) else {
        return ARGUMENT;
    };
    unsafe { copy(noise.server_hello(hello), out) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_client_finish(
    noise: *mut MiningNoise,
    hello: *const [u8; Sizes::SERVER_HELLO],
    out: *mut [u8; KEY_BYTES],
) -> i32 {
    let (Some(noise), Some(hello), false) = (
        unsafe { noise.as_mut() },
        unsafe { hello.as_ref() },
        out.is_null(),
    ) else {
        return ARGUMENT;
    };
    unsafe { copy(noise.client_finish(hello), out) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_client_pin(
    noise: *mut MiningNoise,
    pin_file: *const c_char,
    required: *const [u8; KEY_BYTES],
) -> i32 {
    let (Some(noise), Some(path)) = (unsafe { noise.as_mut() }, unsafe { path(pin_file) }) else {
        return ARGUMENT;
    };
    // On any pin or storage error the session never becomes usable.
    let crate::State::AwaitingTrust(_, key) = noise.state else {
        return status(Error::State);
    };
    match verify_or_pin_server(path, &key, unsafe { required.as_ref() }) {
        Ok(first) => noise
            .trust_server(&key)
            .map(|()| i32::from(first))
            .unwrap_or_else(status),
        Err(err) => {
            noise.state = crate::State::Failed;
            status(err)
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_record_size(prefix: *const [u8; Sizes::PREFIX]) -> i32 {
    let Some(prefix) = (unsafe { prefix.as_ref() }) else {
        return ARGUMENT;
    };
    Sizes::record_size(*prefix)
        .map(|n| n as i32)
        .unwrap_or_else(status)
}

type RecordOperation = fn(&mut MiningNoise, &[u8], &mut [u8]) -> Result<usize, Error>;

unsafe fn transform(
    noise: *mut MiningNoise,
    data: *const u8,
    size: usize,
    out: *mut u8,
    capacity: usize,
    operation: RecordOperation,
) -> i32 {
    let Some(noise) = (unsafe { noise.as_mut() }) else {
        return ARGUMENT;
    };
    if data.is_null() || out.is_null() || size > isize::MAX as usize {
        return ARGUMENT;
    }
    let capacity = capacity.min(Sizes::MAX_RECORD);
    let data = unsafe { std::slice::from_raw_parts(data, size) };
    unsafe { out.write_bytes(0, capacity) };
    let out = unsafe { std::slice::from_raw_parts_mut(out, capacity) };
    operation(noise, data, out)
        .map(|n| n as i32)
        .unwrap_or_else(status)
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_seal(
    noise: *mut MiningNoise,
    data: *const u8,
    size: usize,
    out: *mut u8,
    capacity: usize,
) -> i32 {
    unsafe { transform(noise, data, size, out, capacity, MiningNoise::seal) }
}

#[no_mangle]
pub unsafe extern "C" fn nexus_mining_noise_open(
    noise: *mut MiningNoise,
    data: *const u8,
    size: usize,
    out: *mut u8,
    capacity: usize,
) -> i32 {
    unsafe { transform(noise, data, size, out, capacity, MiningNoise::open) }
}
