use aes::cipher::{block_padding::NoPadding, block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde_json::json;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

type Aes128EcbEnc = ecb::Encryptor<aes::Aes128>;
type Aes128EcbDec = ecb::Decryptor<aes::Aes128>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type HmacSha256 = Hmac<Sha256>;

pub const CHALLENGE_KEY: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
pub const LICENSE_KEY: [u8; 16] = [65, 50, 114, 45, 208, 130, 239, 176, 220, 100, 87, 197, 118, 104, 202, 9];
pub const LICENSE_IV: [u8; 16] = [0u8; 16];
pub const START_KEY: &str = "cacf897a20b6d612ad0c05e011df52bb";

const PRIME_10000TH: u64 = 104729;
const PRIME_20000TH: u64 = 224737;
const PRIME_30000TH: u64 = 350377;
const PC_SIGN_V1: &[u8] = b"ISa3dpGOc8wW7Adn4auACSQmaccrOyR2";
const PC_SIGN_V2: &[u8] = b"nt5FfJbdPzNcl2pkC3zgjO43Knvscxft";

pub fn hex_to_bytes(value: &str) -> Vec<u8> {
    let clean: String = value
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean.is_empty() || clean.len() % 2 != 0 {
        return Vec::new();
    }
    (0..clean.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&clean[i..i + 2], 16).ok())
        .collect()
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

pub fn encrypt_ecb_hex(key: &[u8; 16], data: &[u8]) -> String {
    let enc = Aes128EcbEnc::new_from_slice(key).expect("16-byte key");
    let mut buf = vec![0u8; data.len() + 16];
    buf[..data.len()].copy_from_slice(data);
    let ct = enc
        .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
        .expect("padded encrypt");
    bytes_to_hex(ct)
}

pub fn decrypt_ecb_hex(key: &[u8; 16], hex: &str) -> String {
    let mut bytes = hex_to_bytes(hex);
    if bytes.is_empty() {
        return String::new();
    }
    let Ok(dec) = Aes128EcbDec::new_from_slice(key) else {
        return String::new();
    };
    let Ok(pt) = dec.decrypt_padded_mut::<Pkcs7>(&mut bytes) else {
        return String::new();
    };
    String::from_utf8(pt.to_vec()).unwrap_or_default()
}

pub fn check_challenge_response(response: &str) -> bool {
    let mut bytes = hex_to_bytes(response);
    if bytes.is_empty() {
        return false;
    }
    let Ok(dec) = Aes128EcbDec::new_from_slice(&CHALLENGE_KEY) else {
        return false;
    };
    let Ok(pt) = dec.decrypt_padded_mut::<Pkcs7>(&mut bytes) else {
        return false;
    };
    pt == START_KEY.as_bytes()
}

pub fn make_challenge_response(key: &str) -> String {
    encrypt_ecb_hex(&CHALLENGE_KEY, key.as_bytes())
}

/// Seed is taken from the first two ASCII hex characters of the challenge response,
/// matching EAappEmulater's LSXTcpServer.cs.
pub fn seed_from_challenge(response_hex: &str) -> u32 {
    let b = response_hex.as_bytes();
    if b.len() < 2 {
        return 0;
    }
    ((b[0] as u32) << 8) | (b[1] as u32)
}

/// MSVC CRandom LCG seeded twice, matching EaCrypto.GetLSXKey.
pub fn lsx_key(seed: u32) -> [u8; 16] {
    let mut state: u32 = 7;
    let next_rand = |s: &mut u32| -> u32 {
        *s = s.wrapping_mul(214013).wrapping_add(2531011);
        (*s >> 16) & 0xffff
    };
    let first = next_rand(&mut state);
    state = first.wrapping_add(seed);
    let mut key = [0u8; 16];
    for slot in &mut key {
        *slot = (next_rand(&mut state) & 0xff) as u8;
    }
    key
}

pub fn decrypt_lsx(hex: &str, seed: u32) -> String {
    let key = lsx_key(seed);
    decrypt_ecb_hex(&key, hex)
}

pub fn encrypt_lsx(text: &str, seed: u32) -> String {
    let key = lsx_key(seed);
    encrypt_ecb_hex(&key, text.as_bytes())
}

pub fn decrypt_lsx_fixed(hex: &str) -> String {
    decrypt_ecb_hex(&CHALLENGE_KEY, hex)
}

pub fn encrypt_lsx_fixed(text: &str) -> String {
    encrypt_ecb_hex(&CHALLENGE_KEY, text.as_bytes())
}

fn utc_ymd_hms_ms() -> (i32, u32, u32, u32, u32, u32, u32) {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs() as i64;
    let ms = dur.subsec_millis();
    let days = total_secs.div_euclid(86400);
    let sod = total_secs.rem_euclid(86400) as u32;
    let h = sod / 3600;
    let m = (sod % 3600) / 60;
    let s = sod % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    (year as i32, month as u32, d as u32, h, m, s, ms)
}

/// RTP handshake code used as EARtPLaunchCode.
pub fn rtp_handshake_code() -> String {
    let (year, month, day, _, _, _, _) = utc_ymd_hms_ms();
    let v = (PRIME_10000TH.wrapping_mul(year as u64))
        ^ ((month as u64).wrapping_mul(PRIME_20000TH))
        ^ ((day as u64).wrapping_mul(PRIME_30000TH));
    let mut val = v as u32;
    val = val ^ (val << 16) ^ (val >> 16);
    val.to_string()
}

pub fn game_token_from_license(bytes: &[u8]) -> String {
    let usable = bytes.len() - (bytes.len() % 16);
    if usable == 0 {
        return String::new();
    }
    let Ok(dec) = Aes128CbcDec::new_from_slices(&LICENSE_KEY, &LICENSE_IV) else {
        return String::new();
    };
    let mut buf = bytes[..usable].to_vec();
    let Ok(pt) = dec.decrypt_padded_mut::<NoPadding>(&mut buf) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(pt).replace('\u{0005}', "");
    let lower = text.to_ascii_lowercase();
    if let Some(start) = lower.find("<gametoken>") {
        let content_start = start + "<gametoken>".len();
        if let Some(end_rel) = lower[content_start..].find("</gametoken>") {
            return text[content_start..content_start + end_rel].to_string();
        }
    }
    String::new()
}

fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn base64url(input: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(input)
}

pub fn create_pc_sign() -> String {
    let (y, m, d, hh, mm, ss, ms) = utc_ymd_hms_ms();
    let ts = format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}:{ms:03}");
    let mut rand_byte = [0u8; 1];
    rand::thread_rng().fill_bytes(&mut rand_byte);
    let use_v1 = (rand_byte[0] & 1) == 0;
    let sv = if use_v1 { "v1" } else { "v2" };
    let secret = if use_v1 { PC_SIGN_V1 } else { PC_SIGN_V2 };

    let mid_src = "Microsoft CorporationNoneMicrosoft CorporationNone1970-01-0100:00:00.000000000+0000None";
    let payload = json!({
        "av": "v1",
        "bsn": "None",
        "gid": 0,
        "hsn": "None",
        "mid": fnv1a64(mid_src.as_bytes()).to_string(),
        "msn": "None",
        "sv": sv,
        "ts": ts
    });
    let encoded = base64url(payload.to_string().as_bytes());
    let mut mac = <HmacSha256 as Mac>::new_from_slice(secret).expect("hmac key");
    mac.update(encoded.as_bytes());
    let sig = mac.finalize().into_bytes();
    format!("{}.{}", encoded, base64url(&sig))
}
