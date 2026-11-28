//! Standalone jsonwebtoken RS256 / PEM / malformed-input probe.
//!
//! Exact command:
//! `cargo run --manifest-path backend/dependency-probes/Cargo.toml --bin jwt_rs256`

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const ISSUER: &str = "https://securetoken.google.com/lewo-probe";
const AUDIENCE: &str = "lewo-probe";
const MAX_TOKEN_BYTES: usize = 16 * 1024;

// Deterministic probe key material (not for production).
const PRIVATE_PKCS8_PEM: &str = include_str!("../../fixtures/jwt/private_pkcs8.pem");
const PUBLIC_PEM: &str = include_str!("../../fixtures/jwt/public.pem");
const CERT_PEM: &str = include_str!("../../fixtures/jwt/cert.pem");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    exp: u64,
    iat: u64,
    nbf: u64,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("jwt_rs256: PASS");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("jwt_rs256: FAIL: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    println!("candidate_jsonwebtoken=12.0.0");
    println!("features=rust_crypto,use_pem (default-features=false)");

    let encoding_key = EncodingKey::from_rsa_pem(PRIVATE_PKCS8_PEM.as_bytes())
        .context("load PKCS#8 private PEM")?;
    let decoding_key =
        DecodingKey::from_rsa_pem(PUBLIC_PEM.as_bytes()).context("load SPKI public PEM")?;
    let cert_key =
        DecodingKey::from_rsa_pem(CERT_PEM.as_bytes()).context("load X.509 certificate PEM")?;
    pass("pem_and_x509_key_material");

    let now = now_secs();
    let good = Claims {
        iss: ISSUER.to_owned(),
        aud: AUDIENCE.to_owned(),
        sub: "probe-subject".to_owned(),
        exp: now + 3600,
        iat: now,
        nbf: now,
    };
    let token = encode(&Header::new(Algorithm::RS256), &good, &encoding_key)
        .context("encode RS256 token")?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[AUDIENCE]);
    validation.leeway = 0;
    validation.validate_nbf = true;

    let decoded = decode::<Claims>(&token, &decoding_key, &validation)
        .context("RS256 verification with public PEM")?;
    assert_eq!(decoded.claims.sub, "probe-subject");
    pass("rs256_verification");

    let decoded_cert = decode::<Claims>(&token, &cert_key, &validation)
        .context("RS256 verification with X.509 certificate PEM")?;
    assert_eq!(decoded_cert.claims.sub, "probe-subject");
    pass("x509_certificate_verification");

    // Issuer mismatch
    expect_err(
        "issuer_check",
        decode::<Claims>(&token, &decoding_key, &{
            let mut v = Validation::new(Algorithm::RS256);
            v.leeway = 0;
            v.set_issuer(&["https://securetoken.google.com/other"]);
            v.set_audience(&[AUDIENCE]);
            v
        }),
    )?;

    // Audience mismatch
    expect_err(
        "audience_check",
        decode::<Claims>(&token, &decoding_key, &{
            let mut v = Validation::new(Algorithm::RS256);
            v.leeway = 0;
            v.set_issuer(&[ISSUER]);
            v.set_audience(&["other-project"]);
            v
        }),
    )?;

    // Expired (beyond any default leeway; probe validation uses leeway=0)
    let expired = Claims {
        exp: now - 120,
        iat: now - 180,
        nbf: now - 180,
        ..good.clone()
    };
    let expired_token = encode(&Header::new(Algorithm::RS256), &expired, &encoding_key)?;
    expect_err(
        "expired_token",
        decode::<Claims>(&expired_token, &decoding_key, &validation),
    )?;

    // Not yet valid
    let nbf_future = Claims {
        nbf: now + 3600,
        exp: now + 7200,
        ..good.clone()
    };
    let nbf_token = encode(&Header::new(Algorithm::RS256), &nbf_future, &encoding_key)?;
    expect_err(
        "not_yet_valid_token",
        decode::<Claims>(&nbf_token, &decoding_key, &validation),
    )?;

    // Wrong algorithm (HS256 token against RS256 validation)
    let hs_key = EncodingKey::from_secret(b"probe-hmac-secret-key-material!!")?;
    let hs_token = encode(&Header::new(Algorithm::HS256), &good, &hs_key)?;
    expect_err(
        "wrong_algorithm",
        decode::<Claims>(&hs_token, &decoding_key, &validation),
    )?;

    // Malformed / invalid base64 / invalid JSON / oversized — must not panic
    let oversized = format!("{}.{}.{}", "e30", "e".repeat(MAX_TOKEN_BYTES), "e30");
    assert!(oversized.len() > MAX_TOKEN_BYTES);
    bounded_reject("oversized_token", &oversized, &decoding_key, &validation)?;

    bounded_reject(
        "malformed_segments",
        "not-a-jwt",
        &decoding_key,
        &validation,
    )?;
    bounded_reject("invalid_base64", "@@@.@@@.@@@", &decoding_key, &validation)?;

    let bad_json_payload = URL_SAFE_NO_PAD.encode(b"{not-json");
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    bounded_reject(
        "invalid_json_payload",
        &format!("{header}.{bad_json_payload}.aa"),
        &decoding_key,
        &validation,
    )?;

    // Unsupported key material
    match DecodingKey::from_rsa_pem(
        b"-----BEGIN PUBLIC KEY-----\nnot-a-key\n-----END PUBLIC KEY-----\n",
    ) {
        Ok(_) => bail!("unsupported key material unexpectedly accepted"),
        Err(_) => pass("unsupported_key_material"),
    }

    // Also reject non-RSA PEM pretending to be RSA
    match DecodingKey::from_rsa_pem(
        b"-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIQDummy\n-----END EC PRIVATE KEY-----\n",
    ) {
        Ok(_) => bail!("EC PEM unexpectedly accepted as RSA"),
        Err(_) => pass("non_rsa_key_rejected"),
    }

    // Sanity: STANDARD base64 of garbage is still rejected as JWT
    let junk = STANDARD.encode([0_u8; 32]);
    bounded_reject(
        "opaque_base64_blob",
        &format!("{junk}.{junk}.{junk}"),
        &decoding_key,
        &validation,
    )?;

    Ok(())
}

fn bounded_reject(
    name: &str,
    token: &str,
    key: &DecodingKey,
    validation: &Validation,
) -> Result<()> {
    // Catch panics so malformed input cannot abort the probe process.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode::<Claims>(token, key, validation)
    }));
    match result {
        Ok(Ok(_)) => bail!("{name}: unexpectedly verified"),
        Ok(Err(_)) => {
            pass(name);
            Ok(())
        }
        Err(_) => bail!("{name}: panicked on malformed input"),
    }
}

fn expect_err<T>(name: &str, result: jsonwebtoken::errors::Result<T>) -> Result<()> {
    match result {
        Ok(_) => bail!("{name}: expected verification failure"),
        Err(_) => {
            pass(name);
            Ok(())
        }
    }
}

fn pass(name: &str) {
    println!("case={name} result=pass");
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}
