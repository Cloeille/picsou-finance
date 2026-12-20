//! Enable Banking uses the same RS256 credentials for setup and synchronization.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, Header};
use rsa::pkcs1::{ALGORITHM_ID, RsaPrivateKeyRef, Version};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{PrivateKeyInfoRef, der::Decode};
use rsa::signature::{SignatureEncoding, Signer};
use rsa::{BoxedUint, PrivateKey};
use serde::Serialize;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::AppError;

pub(super) fn parse_pkcs8_pem(pem: &str) -> Result<PrivateKey, String> {
    let cleaned = Zeroizing::new(
        pem.replace("-----BEGIN PRIVATE KEY-----", "")
            .replace("-----END PRIVATE KEY-----", "")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>(),
    );
    let der = Zeroizing::new(
        STANDARD
            .decode(cleaned.as_bytes())
            .map_err(|_| "Unable to decode key".to_owned())?,
    );
    decode_key(&der).ok_or_else(|| "Unable to decode key".to_owned())
}

fn decode_key(der: &[u8]) -> Option<PrivateKey> {
    let info = PrivateKeyInfoRef::from_der(der).ok()?;
    // Preserve the original PKCS#8 contract (rsaEncryption with NULL parameters).
    if info.algorithm != ALGORITHM_ID {
        return None;
    }
    let parts = RsaPrivateKeyRef::try_from(info.private_key).ok()?;
    if parts.version() != Version::TwoPrime {
        return None;
    }

    // Some existing keys have a factor wider than half the modulus. Always use
    // modulus-width storage, never select a policy by inspecting secret factors.
    let n = BoxedUint::from_be_slice_vartime(parts.modulus.as_bytes());
    let e = BoxedUint::from_be_slice_vartime(parts.public_exponent.as_bytes());
    let bits = n.bits_precision();
    let component = |bytes: &[u8]| BoxedUint::from_be_slice(bytes, bits).ok();
    let d = component(parts.private_exponent.as_bytes())?;
    let p = component(parts.prime1.as_bytes())?;
    let q = component(parts.prime2.as_bytes())?;
    PrivateKey::from_components_with_wide_primes(n, e, d, vec![p, q]).ok()
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}

pub(crate) fn sign_jwt(
    key: PrivateKey,
    key_id: String,
    application_id: &str,
    now: i64,
    lifetime_seconds: i64,
) -> Result<String, AppError> {
    let mut header = Header::new(Algorithm::RS256);
    header.typ = None;
    header.kid = Some(key_id);
    let claims = Claims {
        iss: application_id,
        aud: "api.enablebanking.com",
        iat: now,
        exp: now + lifetime_seconds,
    };

    // jsonwebtoken's RSA encoder re-decodes DER with the half-width policy.
    // Sign the compact JWS input directly with the already validated key.
    let header = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).map_err(AppError::internal)?);
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).map_err(AppError::internal)?);
    let input = format!("{header}.{claims}");
    let signature = SigningKey::<Sha256>::new(key)
        .try_sign(input.as_bytes())
        .map_err(AppError::internal)?;
    Ok(format!(
        "{input}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    ))
}
