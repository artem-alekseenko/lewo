use crate::application::PolicyError;
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Purpose separated, length-framed exact issuer/subject encoding. Never Debug keys.
#[derive(Clone)]
pub(crate) struct PrincipalDigest(Vec<u8>);
impl PrincipalDigest {
    pub fn new(secret: Vec<u8>) -> Result<Self, PolicyError> {
        if !(32..=64).contains(&secret.len()) {
            return Err(PolicyError::Unavailable);
        }
        let mut derive =
            Hmac::<Sha256>::new_from_slice(&secret).map_err(|_| PolicyError::Unavailable)?;
        derive.update(b"lewo/account-policy/principal-key/v1");
        Ok(Self(derive.finalize().into_bytes().to_vec()))
    }
    pub fn key(&self, issuer: &str, subject: &str) -> Result<String, PolicyError> {
        if issuer.is_empty()
            || issuer.len() > 512
            || subject.is_empty()
            || subject.chars().count() > 128
            || issuer.chars().chain(subject.chars()).any(char::is_control)
        {
            return Err(PolicyError::InvalidRequest);
        }
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.0).map_err(|_| PolicyError::Unavailable)?;
        for value in [issuer, subject] {
            mac.update(&(value.len() as u64).to_be_bytes());
            mac.update(value.as_bytes());
        }
        Ok(format!("ap1:{}", hex::encode(mac.finalize().into_bytes())))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digest_is_versioned_keyed_and_unambiguous() {
        let a = PrincipalDigest::new(vec![1; 32]).unwrap();
        let b = PrincipalDigest::new(vec![2; 32]).unwrap();
        let key = a.key("issuer", "private-uid").unwrap();
        assert_eq!(key.len(), 68);
        assert!(!key.contains("private-uid"));
        assert_ne!(key, b.key("issuer", "private-uid").unwrap());
        assert_ne!(a.key("ab", "c").unwrap(), a.key("a", "bc").unwrap());
    }
}
