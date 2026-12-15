use std::io;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    hmac,
};

pub const SEALED_PREFIX: &str = "v1:";

const KEY_BYTES: usize = 32;
const HASH_CONTEXT: &[u8] = b"ledgerscope rpc url hash";

pub struct SecretBox {
    key: LessSafeKey,
    hash_key: hmac::Key,
}

impl SecretBox {
    pub fn from_text(text: &str) -> Result<Self, io::Error> {
        let text = text.trim();
        let bytes = decode_key(text).ok_or_else(|| {
            io::Error::other(
                "the rpc secrets key must be 32 random bytes as base64 or 64 hex characters",
            )
        })?;
        let unbound = UnboundKey::new(&AES_256_GCM, &bytes)
            .map_err(|_| io::Error::other("the rpc secrets key was refused"))?;
        let master = hmac::Key::new(hmac::HMAC_SHA256, &bytes);
        let derived = hmac::sign(&master, HASH_CONTEXT);
        Ok(Self {
            key: LessSafeKey::new(unbound),
            hash_key: hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref()),
        })
    }

    pub fn seal(&self, plain: &str, context: &str) -> Result<String, io::Error> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce)
            .map_err(|error| io::Error::other(format!("no random source: {error}")))?;
        let mut buffer = plain.as_bytes().to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(context.as_bytes()),
                &mut buffer,
            )
            .map_err(|_| io::Error::other("could not seal a secret"))?;
        let mut packed = nonce.to_vec();
        packed.extend_from_slice(&buffer);
        Ok(format!("{SEALED_PREFIX}{}", URL_SAFE_NO_PAD.encode(packed)))
    }

    pub fn open(&self, sealed: &str, context: &str) -> Result<String, io::Error> {
        let broken = || io::Error::other("a stored secret could not be opened with this key");
        let body = sealed.strip_prefix(SEALED_PREFIX).ok_or_else(broken)?;
        let mut packed = URL_SAFE_NO_PAD.decode(body).map_err(|_| broken())?;
        if packed.len() < NONCE_LEN {
            return Err(broken());
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&packed[..NONCE_LEN]);
        let plain = self
            .key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(context.as_bytes()),
                &mut packed[NONCE_LEN..],
            )
            .map_err(|_| broken())?;
        String::from_utf8(plain.to_vec()).map_err(|_| broken())
    }

    pub fn fingerprint(&self, text: &str) -> String {
        hex::encode(hmac::sign(&self.hash_key, text.as_bytes()).as_ref())
    }
}

pub fn is_sealed(text: &str) -> bool {
    text.starts_with(SEALED_PREFIX)
}

fn decode_key(text: &str) -> Option<Vec<u8>> {
    if text.len() == KEY_BYTES * 2
        && let Ok(bytes) = hex::decode(text)
    {
        return Some(bytes);
    }
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(text).ok())
        .filter(|bytes| bytes.len() == KEY_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> SecretBox {
        SecretBox::from_text(&"ab".repeat(32)).unwrap()
    }

    #[test]
    fn a_secret_opens_only_in_its_own_place() {
        let secrets = secrets();
        let sealed = secrets.seal("hunter2", "node-1:x-api-key").unwrap();

        assert!(is_sealed(&sealed));
        assert!(!sealed.contains("hunter2"));
        assert_eq!(
            secrets.open(&sealed, "node-1:x-api-key").unwrap(),
            "hunter2"
        );
        assert!(secrets.open(&sealed, "node-2:x-api-key").is_err());
        assert_ne!(sealed, secrets.seal("hunter2", "node-1:x-api-key").unwrap());
    }

    #[test]
    fn another_key_cannot_open_it() {
        let sealed = secrets().seal("hunter2", "ctx").unwrap();
        let other = SecretBox::from_text(&"cd".repeat(32)).unwrap();

        assert!(other.open(&sealed, "ctx").is_err());
        assert_ne!(
            other.fingerprint("https://a"),
            secrets().fingerprint("https://a")
        );
        assert_eq!(
            secrets().fingerprint("https://a"),
            secrets().fingerprint("https://a")
        );
    }

    #[test]
    fn keys_come_as_hex_or_base64_and_must_be_32_bytes() {
        assert!(SecretBox::from_text(&STANDARD.encode([7u8; 32])).is_ok());
        assert!(SecretBox::from_text(&URL_SAFE_NO_PAD.encode([7u8; 32])).is_ok());
        assert!(SecretBox::from_text("short").is_err());
        assert!(SecretBox::from_text(&STANDARD.encode([7u8; 16])).is_err());
    }
}
