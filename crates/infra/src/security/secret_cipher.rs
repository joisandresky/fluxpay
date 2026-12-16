use fluxpay_core::application::errors::CoreRepositoryError;
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};

pub struct SecretCipher(LessSafeKey);

impl SecretCipher {
    pub fn new(key: [u8; 32]) -> Self {
        let key = UnboundKey::new(&AES_256_GCM, &key).expect("AES-256 requires a 32-byte key");
        Self(LessSafeKey::new(key))
    }

    pub fn encrypt(&self, aad: &str, plaintext: &[u8]) -> Result<Vec<u8>, CoreRepositoryError> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| CoreRepositoryError::Unexpected)?;
        let mut ciphertext = plaintext.to_vec();
        self.0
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

    pub fn decrypt(&self, aad: &str, mut stored: Vec<u8>) -> Result<Vec<u8>, CoreRepositoryError> {
        let (nonce, ciphertext) = stored
            .split_at_mut_checked(NONCE_LEN)
            .ok_or(CoreRepositoryError::Unexpected)?;
        let nonce =
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| CoreRepositoryError::Unexpected)?;
        let plaintext = self
            .0
            .open_in_place(nonce, Aad::from(aad.as_bytes()), ciphertext)
            .map_err(|_| CoreRepositoryError::Unexpected)?;
        Ok(plaintext.to_vec())
    }
}
