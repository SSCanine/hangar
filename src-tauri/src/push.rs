//! Alerts on a paired phone (Web Push): this PC hands an encrypted message straight to the push
//! service of the phone's browser (Apple, Google, Mozilla or Microsoft). Hangar has no server in
//! between.
//!
//! The push service sees: this PC's internet address, which subscription it is for, when, how urgent,
//! and a padded size. It can't read the message (RFC 8291): only the phone's browser holds that key.
//! The signature (VAPID, RFC 8292) is a key pair made for this Hangar only.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use ring::{aead, agreement, hkdf, rand, signature};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Every message is filled up to this size, so its length says nothing.
const PADDED: usize = 1024;
/// A phone that is off gets the alert later, but not the next day.
const TTL: &str = "21600";

/// What the phone's browser gave for reaching it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Subscription {
    pub endpoint: String,
    /// The browser's public key and shared secret, base64url.
    pub p256dh: String,
    pub auth: String,
}

fn bytes(s: &str) -> Result<Vec<u8>, String> {
    B64.decode(s.trim().trim_end_matches('=')).map_err(|_| "The phone's alert key is damaged.".to_string())
}

const FAILED: &str = "Couldn't encrypt the alert.";

/// Only the browsers' own push services: this PC never calls another address a phone names.
pub fn known_service(endpoint: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(endpoint) else { return false };
    let host = u.host_str().unwrap_or("");
    let at = |domain: &str| host.strip_suffix(domain).is_some_and(|sub| sub.ends_with('.'));
    u.scheme() == "https"
        && u.port().is_none()
        && u.username().is_empty()
        && (host == "fcm.googleapis.com" || at("push.apple.com") || at("push.services.mozilla.com") || at("notify.windows.com"))
}

impl Subscription {
    /// Refuses what can't be a real one before it is kept.
    pub fn check(&self) -> Result<(), String> {
        if !known_service(&self.endpoint) || self.endpoint.len() > 2000 {
            return Err("Hangar doesn't know this browser's push service.".into());
        }
        if bytes(&self.p256dh)?.len() != 65 || bytes(&self.auth)?.len() != 16 {
            return Err("The phone's alert key is damaged.".into());
        }
        Ok(())
    }
}

/// This Hangar's signing key.
pub struct Key(signature::EcdsaKeyPair);

impl Key {
    /// A new key, as it is kept in remote.json.
    pub fn make() -> Result<String, String> {
        let doc = signature::EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &rand::SystemRandom::new());
        doc.map(|d| B64.encode(d.as_ref())).map_err(|_| "Couldn't make a key for alerts.".into())
    }

    pub fn read(saved: &str) -> Option<Key> {
        signature::EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &bytes(saved).ok()?, &rand::SystemRandom::new()).ok().map(Key)
    }

    /// What the phone's browser subscribes with.
    pub fn public(&self) -> String {
        B64.encode(signature::KeyPair::public_key(&self.0).as_ref())
    }

    /// The Authorization header for one push service. `now` in seconds.
    fn authorization(&self, endpoint: &reqwest::Url, contact: &str, now: i64) -> Result<String, String> {
        let claims = serde_json::json!({ "aud": endpoint.origin().ascii_serialization(), "exp": now + 12 * 3600, "sub": contact });
        let text = format!("{}.{}", B64.encode(r#"{"typ":"JWT","alg":"ES256"}"#), B64.encode(claims.to_string()));
        let sig = self.0.sign(&rand::SystemRandom::new(), text.as_bytes()).map_err(|_| "Couldn't sign the alert.".to_string())?;
        Ok(format!("vapid t={text}.{}, k={}", B64.encode(sig.as_ref()), self.public()))
    }
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(salt: &[u8], secret: &[u8], info: &[&[u8]], len: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0; len];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret).expand(info, Len(len)).and_then(|o| o.fill(&mut out)).map_err(|_| FAILED.to_string())?;
    Ok(out)
}

/// The content key and nonce both sides work out (RFC 8291, section 3.4).
fn keys(shared: &[u8], auth: &[u8], phone: &[u8], ours: &[u8], salt: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let ikm = derive(auth, shared, &[b"WebPush: info\0", phone, ours], 32)?;
    Ok((derive(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16)?, derive(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12)?))
}

/// The request body: a header (salt, record size, our public key) and one encrypted record.
fn seal(shared: &[u8], auth: &[u8], phone: &[u8], ours: &[u8], salt: &[u8; 16], text: &[u8], padded: usize) -> Result<Vec<u8>, String> {
    let (key, nonce) = keys(shared, auth, phone, ours, salt)?;
    let mut record = text.to_vec();
    record.push(2); // the last record; zeros after it are padding
    record.resize(record.len().max(padded), 0);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).map_err(|_| FAILED.to_string())?);
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| FAILED.to_string())?;
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record).map_err(|_| FAILED.to_string())?;
    let mut out = salt.to_vec();
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(ours.len() as u8);
    out.extend_from_slice(ours);
    out.extend_from_slice(&record);
    Ok(out)
}

fn encrypt(sub: &Subscription, text: &[u8]) -> Result<Vec<u8>, String> {
    let rng = rand::SystemRandom::new();
    let (phone, auth) = (bytes(&sub.p256dh)?, bytes(&sub.auth)?);
    let mine = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).map_err(|_| FAILED.to_string())?;
    let ours = mine.compute_public_key().map_err(|_| FAILED.to_string())?;
    let salt: [u8; 16] = rand::generate(&rng).map_err(|_| FAILED.to_string())?.expose();
    agreement::agree_ephemeral(mine, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &phone), |shared| seal(shared, &auth, &phone, ours.as_ref(), &salt, text, PADDED)).map_err(|_| "The phone's alert key is damaged.".to_string())?
}

fn request(key: &Key, sub: &Subscription, contact: &str, text: &[u8], now: i64) -> Result<reqwest::Request, String> {
    let url = reqwest::Url::parse(&sub.endpoint).map_err(|e| e.to_string())?;
    reqwest::Client::new()
        .post(url.clone())
        .header("authorization", key.authorization(&url, contact, now)?)
        .header("content-encoding", "aes128gcm")
        .header("content-type", "application/octet-stream")
        .header("ttl", TTL)
        .header("urgency", "high")
        .body(encrypt(sub, text)?)
        .build()
        .map_err(|e| e.to_string())
}

#[derive(Debug, PartialEq)]
pub enum Sent {
    Yes,
    /// The phone took the subscription back (404 or 410): forget it.
    Gone,
}

/// Hands one alert to the push service, with a second try when it is busy or can't be reached.
/// `contact`: an https address the push service can look at, as VAPID asks for.
pub async fn send(key: &Key, sub: &Subscription, contact: &str, text: &[u8], now: i64) -> Result<Sent, String> {
    if !known_service(&sub.endpoint) {
        return Err("Hangar doesn't know this browser's push service.".into());
    }
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
    let mut again = true;
    loop {
        let problem = match client.execute(request(key, sub, contact, text, now)?).await.map(|r| r.status().as_u16()) {
            Ok(200..=299) => return Ok(Sent::Yes),
            Ok(404 | 410) => return Ok(Sent::Gone),
            Ok(s @ (429 | 500..=599)) => format!("The phone's push service is busy ({s})."),
            Ok(s) => return Err(format!("The phone's push service refused the alert ({s}).")),
            Err(_) => "Couldn't reach the phone's push service.".to_string(),
        };
        if !std::mem::take(&mut again) {
            return Err(problem);
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up phone: the other side of `encrypt`.
    pub struct Phone {
        key: agreement::EphemeralPrivateKey,
        public: Vec<u8>,
        pub sub: Subscription,
    }

    impl Phone {
        pub fn new(endpoint: &str) -> Phone {
            let key = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rand::SystemRandom::new()).unwrap();
            let public = key.compute_public_key().unwrap().as_ref().to_vec();
            let sub = Subscription { endpoint: endpoint.into(), p256dh: B64.encode(&public), auth: B64.encode([7u8; 16]) };
            Phone { key, public, sub }
        }

        pub fn open(self, body: &[u8]) -> Vec<u8> {
            let (salt, ours, record) = (&body[..16], &body[21..86], &body[86..]);
            let their = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ours.to_vec());
            let (key, nonce) = agreement::agree_ephemeral(self.key, &their, |shared| keys(shared, &[7; 16], &self.public, ours, salt).unwrap()).unwrap();
            let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap());
            let mut record = record.to_vec();
            let plain = key.open_in_place(aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(), aead::Aad::empty(), &mut record).unwrap();
            let end = plain.iter().rposition(|b| *b != 0).unwrap();
            assert_eq!(plain[end], 2);
            plain[..end].to_vec()
        }
    }

    /// The worked example of RFC 8291 (section 5 and appendix A).
    #[test]
    fn encrypts_as_the_standard_says() {
        let b = |s: &str| bytes(s).unwrap();
        let salt: [u8; 16] = b("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let out = seal(
            &b("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            &b("BTBZMqHH6r4Tts7J_aSIgg"),
            &b("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &b("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"),
            &salt,
            b"When I grow up, I want to be a watermelon",
            0,
        );
        let want = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
        assert_eq!(B64.encode(out.unwrap()), want);
    }

    #[test]
    fn only_the_phone_reads_it_and_the_size_says_nothing() {
        let key = Key::read(&Key::make().unwrap()).unwrap();
        let sizes: Vec<usize> = ["a".to_string(), "b".repeat(700)]
            .iter()
            .map(|text| {
                let phone = Phone::new("https://web.push.apple.com/abc");
                let req = request(&key, &phone.sub, "https://example.com/", text.as_bytes(), 1_000).unwrap();
                let body = req.body().unwrap().as_bytes().unwrap().to_vec();
                assert_eq!(phone.open(&body), text.as_bytes());
                body.len()
            })
            .collect();
        assert_eq!(sizes[0], sizes[1]);
        assert!(sizes[0] <= 4096);
    }

    #[test]
    fn the_signature_is_for_that_service_and_not_for_long() {
        let saved = Key::make().unwrap();
        let key = Key::read(&saved).unwrap();
        assert!(Key::read("").is_none() && Key::read("nonsense").is_none());
        let head = key.authorization(&reqwest::Url::parse("https://fcm.googleapis.com/fcm/send/x").unwrap(), "https://example.com/", 1_000).unwrap();
        let (token, public) = head.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!((public, bytes(public).unwrap().len()), (key.public().as_str(), 65));
        let (text, sig) = token.rsplit_once('.').unwrap();
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, bytes(public).unwrap()).verify(text.as_bytes(), &bytes(sig).unwrap()).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&bytes(text.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!(claims, serde_json::json!({"aud": "https://fcm.googleapis.com", "exp": 1_000 + 12 * 3600, "sub": "https://example.com/"}));
    }

    #[test]
    fn only_browsers_push_services_are_called() {
        for ok in ["https://web.push.apple.com/Q", "https://fcm.googleapis.com/fcm/send/a:b", "https://updates.push.services.mozilla.com/wpush/v2/x", "https://wns2-by3p.notify.windows.com/w/?token=x"] {
            assert!(known_service(ok), "{ok}");
        }
        for bad in ["http://web.push.apple.com/Q", "https://example.com/", "https://192.168.0.1/", "https://evilpush.apple.com/x", "https://push.apple.com.example.com/", "https://fcm.googleapis.com:8443/x", "https://fcm.googleapis.com@example.com/x", ""] {
            assert!(!known_service(bad), "{bad}");
        }
        let mut sub = Phone::new("https://web.push.apple.com/abc").sub;
        assert!(sub.check().is_ok());
        sub.auth = "short".into();
        assert!(sub.check().is_err());
    }

    /// A real push service, with a browser of yours on the other side: `PUSH_LIVE_DIR=<folder> cargo test
    /// push_live -- --ignored` writes key.txt there, waits for sub.json (the browser's subscription for
    /// that key) and sends one test alert.
    #[tokio::test]
    #[ignore]
    async fn push_live() {
        let dir = std::path::PathBuf::from(std::env::var("PUSH_LIVE_DIR").expect("PUSH_LIVE_DIR"));
        let key = Key::read(&Key::make().unwrap()).unwrap();
        std::fs::write(dir.join("key.txt"), key.public()).unwrap();
        let file = dir.join("sub.json");
        for _ in 0..120 {
            if file.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let sub: Subscription = serde_json::from_slice(&std::fs::read(file).expect("sub.json")).unwrap();
        sub.check().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert_eq!(send(&key, &sub, "https://example.com/", br#"{"kind":"test"}"#, now).await, Ok(Sent::Yes));
    }
}
