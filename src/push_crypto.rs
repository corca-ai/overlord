//! Web Push cryptographic & protocol helpers (RFC 8291 aes128gcm + RFC 8292 VAPID ES256).
use aes_gcm::{Aes128Gcm, KeyInit, Nonce, aead::Aead};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdh::diffie_hellman,
    ecdsa::{Signature, SigningKey, signature::Signer},
    elliptic_curve::sec1::ToEncodedPoint,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize)]
pub struct VapidKeys {
    pub private_key: String,
    pub public_key: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|e| format!("random: {e}"))?;
    Ok(buf)
}

pub fn generate_p256() -> Result<(SecretKey, Vec<u8>), String> {
    for _ in 0..8 {
        let bytes = random_bytes::<32>()?;
        if let Ok(secret) = SecretKey::from_slice(&bytes) {
            let pub_bytes = secret.public_key().to_encoded_point(false).as_bytes().to_vec();
            return Ok((secret, pub_bytes));
        }
    }
    Err("failed to generate P-256 key".into())
}

pub fn endpoint_origin(endpoint: &str) -> Result<String, String> {
    let rest = endpoint.strip_prefix("https://").ok_or("https endpoint required")?;
    let host = rest.split('/').next().ok_or("invalid endpoint host")?;
    if host.is_empty() {
        return Err("empty endpoint host".into());
    }
    Ok(format!("https://{host}"))
}

pub fn vapid_auth_header(vapid: &VapidKeys, endpoint: &str) -> Result<String, String> {
    let aud = endpoint_origin(endpoint)?;
    let exp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        + 43_200;
    let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let sub = std::env::var("OVERLORD_VAPID_SUBJECT")
        .ok()
        .filter(|v| v.starts_with("mailto:") || v.starts_with("https://"))
        .unwrap_or_else(|| "mailto:overlord@example.com".into());
    let claims =
        B64.encode(serde_json::to_vec(&json!({ "aud": aud, "exp": exp, "sub": sub })).map_err(|e| e.to_string())?);
    let unsigned = format!("{header}.{claims}");
    let priv_bytes = B64.decode(&vapid.private_key).map_err(|_| "bad vapid private key")?;
    let signing = SigningKey::from_slice(&priv_bytes).map_err(|_| "bad vapid signing key")?;
    let sig: Signature = signing.sign(unsigned.as_bytes());
    let token = format!("{unsigned}.{}", B64.encode(sig.to_bytes()));
    Ok(format!("vapid t={token}, k={}", vapid.public_key))
}

fn derive_aes_keys(
    ua_pub_bytes: &[u8],
    auth_secret: &[u8],
    as_pub_bytes: &[u8],
    shared: &[u8],
    salt: &[u8; 16],
) -> Result<([u8; 16], [u8; 12]), String> {
    let mut key_info = Vec::with_capacity(14 + 65 + 65);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(ua_pub_bytes);
    key_info.extend_from_slice(as_pub_bytes);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth_secret), shared)
        .expand(&key_info, &mut ikm)
        .map_err(|_| "hkdf ikm failed")?;
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let (mut cek, mut nonce) = ([0u8; 16], [0u8; 12]);
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| "hkdf cek failed")?;
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| "hkdf nonce failed")?;
    Ok((cek, nonce))
}

pub fn encrypt_payload(sub: &Subscription, payload: &[u8]) -> Result<Vec<u8>, String> {
    let ua_pub_bytes = B64.decode(&sub.p256dh).map_err(|_| "bad p256dh")?;
    let auth_secret = B64.decode(&sub.auth).map_err(|_| "bad auth")?;
    let ua_pub = PublicKey::from_sec1_bytes(&ua_pub_bytes).map_err(|_| "bad ua public key")?;
    let (as_secret, as_pub_bytes) = generate_p256()?;
    let shared = diffie_hellman(as_secret.to_nonzero_scalar(), ua_pub.as_affine());
    let salt = random_bytes::<16>()?;
    let (cek, nonce_bytes) = derive_aes_keys(
        &ua_pub_bytes,
        &auth_secret,
        &as_pub_bytes,
        shared.raw_secret_bytes(),
        &salt,
    )?;
    let mut plain = Vec::with_capacity(payload.len() + 1);
    plain.extend_from_slice(payload);
    plain.push(0x02);
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|_| "aes key failed")?;
    let ciphertext = cipher
        .encrypt(&Nonce::from(nonce_bytes), plain.as_slice())
        .map_err(|_| "aes encrypt failed")?;
    let mut body = Vec::with_capacity(16 + 4 + 1 + 65 + ciphertext.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(as_pub_bytes.len() as u8);
    body.extend_from_slice(&as_pub_bytes);
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_origin_validates_https_and_host() {
        assert_eq!(
            endpoint_origin("https://web.push.apple.com/Q123/abc").unwrap(),
            "https://web.push.apple.com"
        );
        assert_eq!(
            endpoint_origin("https://fcm.googleapis.com:443/fcm/send/tok").unwrap(),
            "https://fcm.googleapis.com:443"
        );
        assert!(endpoint_origin("http://web.push.apple.com/Q123").is_err());
        assert!(endpoint_origin("https:///no-host").is_err());
        assert!(endpoint_origin("https://").is_err());
        assert!(endpoint_origin("").is_err());
    }

    #[test]
    fn vapid_header_and_aes128gcm_encryption_produce_valid_envelopes() {
        let (vapid_sk, vapid_pk) = generate_p256().unwrap();
        let vapid = VapidKeys {
            private_key: B64.encode(vapid_sk.to_bytes()),
            public_key: B64.encode(vapid_pk),
        };
        let auth = vapid_auth_header(&vapid, "https://web.push.apple.com/Q123").unwrap();
        assert!(auth.starts_with("vapid t="));
        assert!(auth.contains(", k="));

        let (_, ua_pk) = generate_p256().unwrap();
        let sub = Subscription {
            endpoint: "https://web.push.apple.com/Q123".into(),
            p256dh: B64.encode(ua_pk),
            auth: B64.encode([7u8; 16]),
        };
        let payload = br#"{"title":"mac-studio","body":"done"}"#;
        let encrypted = encrypt_payload(&sub, payload).unwrap();
        // 16 salt + 4 rs + 1 idlen + 65 pubkey + payload + 1 delimiter + 16 GCM tag
        assert_eq!(encrypted.len(), 16 + 4 + 1 + 65 + payload.len() + 1 + 16);
        assert_eq!(encrypted[20], 65);
    }
}
