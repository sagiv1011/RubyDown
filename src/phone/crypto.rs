//! Key derivation, signing and sealing of the tunnel address (wire-compatible with phone.py).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::{URL_SAFE_NO_PAD, URL_SAFE_NO_PAD_INDIFFERENT};
use hmac::{Hmac, Mac};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use sha2::{Digest, Sha256};

pub fn b64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Accepts the text with or without padding, like Python's urlsafe_b64decode with padding added.
pub fn b64url_decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD_INDIFFERENT.decode(text.trim_end_matches('=')).ok()
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand::fill(&mut buf[..]);
    buf
}

pub fn derive(key: &[u8], label: &str) -> [u8; 32] {
    // HMAC accepts keys of any length, so new_from_slice cannot fail
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).unwrap_or_else(|_| {
        <Hmac<Sha256> as KeyInit>::new_from_slice(&[0u8; 32]).expect("hmac key")
    });
    mac.update(b"rubydown:");
    mac.update(label.as_bytes());
    mac.finalize().into_bytes().into()
}

pub fn relay_topic(key: &[u8]) -> String {
    format!("rd{}", &hex::encode(derive(key, "topic"))[..40])
}

pub fn api_token(key: &[u8]) -> String {
    b64url(&derive(key, "api"))
}

/// Only the hash is kept, so the settings file cannot be used to act as a phone.
pub fn device_hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

pub fn new_signing_key() -> SigningKey {
    loop {
        if let Ok(key) = SigningKey::from_slice(&random_bytes::<32>()) {
            return key;
        }
    }
}

/// The private key as it is stored in phone.json: base64url of the PKCS8 DER.
pub fn signing_key_text(key: &SigningKey) -> Option<String> {
    key.to_pkcs8_der().ok().map(|der| b64url(der.as_bytes()))
}

pub fn load_signing_key(text: &str) -> Option<SigningKey> {
    SigningKey::from_pkcs8_der(&b64url_decode(text)?).ok()
}

/// The public half, as it appears in the QR link (uncompressed X9.62 point).
pub fn public_key_text(key: &SigningKey) -> String {
    b64url(key.verifying_key().to_sec1_point(false).as_bytes())
}

/// Signs the tunnel address and encrypts it, so the relay cannot read it and nobody
/// but this computer can announce one.
pub fn seal_address(key: &[u8], signing_key: &SigningKey, url: &str) -> Option<String> {
    let nonce: [u8; 12] = random_bytes();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let signature: Signature = signing_key.sign(format!("rubydown:address:{url}:{ts}").as_bytes());
    let payload = serde_json::json!({"url": url, "ts": ts, "sig": b64url(&signature.to_bytes())});
    let cipher = Aes256Gcm::new_from_slice(&derive(key, "encrypt")).ok()?;
    let encrypted = cipher
        .encrypt(&Nonce::try_from(&nonce[..]).ok()?, payload.to_string().as_bytes())
        .ok()?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&encrypted);
    Some(b64url(&out))
}

/// Constant-time comparison of two byte strings.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
