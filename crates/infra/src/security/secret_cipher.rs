use fluxpay_core::application::errors::CoreRepositoryError;
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};

pub struct SecretCipher {
    current: LessSafeKey,
    previous: Vec<LessSafeKey>,
}

impl SecretCipher {
    pub fn new(key: [u8; 32]) -> Self {
        Self::new_with_previous(key, &[])
    }

    pub fn new_with_previous(key: [u8; 32], previous_keys: &[[u8; 32]]) -> Self {
        let current = UnboundKey::new(&AES_256_GCM, &key).expect("AES-256 requires a 32-byte key");
        let previous = previous_keys
            .iter()
            .map(|key| {
                LessSafeKey::new(
                    UnboundKey::new(&AES_256_GCM, key)
                        .expect("AES-256 requires a 32-byte previous key"),
                )
            })
            .collect();
        Self {
            current: LessSafeKey::new(current),
            previous,
        }
    }

    pub fn encrypt(&self, aad: &str, plaintext: &[u8]) -> Result<Vec<u8>, CoreRepositoryError> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| CoreRepositoryError::Unexpected)?;
        let mut ciphertext = plaintext.to_vec();
        self.current
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad.as_bytes()),
                &mut ciphertext,
            )
            .map_err(|_| CoreRepositoryError::Unexpected)?;
        let mut stored = nonce.to_vec();
        stored.extend(ciphertext);
        Ok(stored)
    }

    pub fn decrypt(&self, aad: &str, stored: Vec<u8>) -> Result<Vec<u8>, CoreRepositoryError> {
        if let Ok(plaintext) = decrypt_with(&self.current, aad, stored.clone()) {
            return Ok(plaintext);
        }
        for key in &self.previous {
            if let Ok(plaintext) = decrypt_with(key, aad, stored.clone()) {
                return Ok(plaintext);
            }
        }
        Err(CoreRepositoryError::Unexpected)
    }
}

fn decrypt_with(
    key: &LessSafeKey,
    aad: &str,
    mut stored: Vec<u8>,
) -> Result<Vec<u8>, CoreRepositoryError> {
    let (nonce, ciphertext) = stored
        .split_at_mut_checked(NONCE_LEN)
        .ok_or(CoreRepositoryError::Unexpected)?;
    let nonce =
        Nonce::try_assume_unique_for_key(nonce).map_err(|_| CoreRepositoryError::Unexpected)?;
    let plaintext = key
        .open_in_place(nonce, Aad::from(aad.as_bytes()), ciphertext)
        .map_err(|_| CoreRepositoryError::Unexpected)?;
    Ok(plaintext.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_key_decrypts_old_ciphertext_and_current_key_encrypts_new() {
        let old_key = [7u8; 32];
        let new_key = [9u8; 32];
        let old_cipher = SecretCipher::new(old_key);
        let old_value = old_cipher.encrypt("aad", b"old-secret").unwrap();

        let rotated = SecretCipher::new_with_previous(new_key, &[old_key]);
        assert_eq!(
            rotated.decrypt("aad", old_value.clone()).unwrap(),
            b"old-secret"
        );

        let new_value = rotated.encrypt("aad", b"new-secret").unwrap();
        assert_eq!(
            rotated.decrypt("aad", new_value.clone()).unwrap(),
            b"new-secret"
        );
        assert!(old_cipher.decrypt("aad", new_value).is_err());
        assert!(
            SecretCipher::new(new_key)
                .decrypt("aad", old_value)
                .is_err()
        );
    }
}
