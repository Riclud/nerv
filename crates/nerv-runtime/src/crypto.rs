//! Random bytes from the system, and the hashes and HMACs of ring. A hash in progress stays
//! here between `update`s, so a big input never has to sit whole in JS.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use nerv_engine::{OpError, Value};
use ring::{digest, hmac};

/// A hash or an HMAC that `update` feeds.
enum Running {
    Hash(digest::Context),
    Hmac(hmac::Context),
}

#[derive(Default)]
pub struct Hashes {
    next_id: Cell<u64>,
    running: RefCell<HashMap<u64, Running>>,
}

/// Node's names for the digests ring has. MD5 is not one of them.
fn digest_of(name: &str) -> Result<&'static digest::Algorithm, OpError> {
    match name.to_ascii_lowercase().as_str() {
        "sha1" | "sha-1" => Ok(&digest::SHA1_FOR_LEGACY_USE_ONLY),
        "sha256" | "sha-256" => Ok(&digest::SHA256),
        "sha384" | "sha-384" => Ok(&digest::SHA384),
        "sha512" | "sha-512" => Ok(&digest::SHA512),
        _ => Err(unsupported(name)),
    }
}

fn hmac_of(name: &str) -> Result<hmac::Algorithm, OpError> {
    match name.to_ascii_lowercase().as_str() {
        "sha1" | "sha-1" => Ok(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY),
        "sha256" | "sha-256" => Ok(hmac::HMAC_SHA256),
        "sha384" | "sha-384" => Ok(hmac::HMAC_SHA384),
        "sha512" | "sha-512" => Ok(hmac::HMAC_SHA512),
        _ => Err(unsupported(name)),
    }
}

fn unsupported(name: &str) -> OpError {
    // Node's code, which comes from OpenSSL; the message says what nerv has.
    OpError::new(
        "ERR_OSSL_EVP_UNSUPPORTED",
        format!("digest {name} is not supported; nerv has sha1, sha256, sha384 and sha512"),
    )
}

/// `size` random bytes from the system.
pub fn random(size: usize) -> Result<Value, OpError> {
    let mut bytes = vec![0; size];

    getrandom::getrandom(&mut bytes).map_err(|error| {
        OpError::new(
            "EIO",
            format!("EIO: no random bytes from the system: {error}"),
        )
    })?;

    Ok(Value::Bytes(bytes))
}

impl Hashes {
    /// Starts a hash, or an HMAC when there is a key; gives its id.
    pub fn start(&self, algorithm: &str, key: Option<Vec<u8>>) -> Result<Value, OpError> {
        let running = match key {
            Some(key) => Running::Hmac(hmac::Context::with_key(&hmac::Key::new(
                hmac_of(algorithm)?,
                &key,
            ))),
            None => Running::Hash(digest::Context::new(digest_of(algorithm)?)),
        };

        let id = self.next_id.get() + 1;

        self.next_id.set(id);
        self.running.borrow_mut().insert(id, running);

        Ok(Value::Number(id as f64))
    }

    pub fn update(&self, id: u64, data: &[u8]) -> Result<Value, OpError> {
        let mut running = self.running.borrow_mut();

        match running.get_mut(&id).ok_or_else(finished)? {
            Running::Hash(context) => context.update(data),
            Running::Hmac(context) => context.update(data),
        }

        Ok(Value::Undefined)
    }

    /// The digest; the hash is gone after it, as in Node.
    pub fn finish(&self, id: u64) -> Result<Value, OpError> {
        let running = self.running.borrow_mut().remove(&id).ok_or_else(finished)?;

        let bytes = match running {
            Running::Hash(context) => context.finish().as_ref().to_vec(),
            Running::Hmac(context) => context.sign().as_ref().to_vec(),
        };

        Ok(Value::Bytes(bytes))
    }

    /// Forgets a hash nobody finished.
    pub fn drop_hash(&self, id: u64) -> Value {
        self.running.borrow_mut().remove(&id);

        Value::Undefined
    }
}

fn finished() -> OpError {
    OpError::new("ERR_CRYPTO_HASH_FINALIZED", "Digest already called")
}
