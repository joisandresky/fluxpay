use fluxpay_core::{application::errors::CoreRepositoryError, domain::payment::PaymentCreated};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};

pub(crate) struct PaymentReplayCipher(LessSafeKey);

impl PaymentReplayCipher {
    pub(crate) fn new(key: [u8; 32]) -> Self {
        let key = UnboundKey::new(&AES_256_GCM, &key).expect("AES-256 requires a 32-byte key");
        Self(LessSafeKey::new(key))
    }

    pub(crate) fn encrypt(
        &self,
        record_id: &str,
        response: &PaymentCreated,
    ) -> Result<Vec<u8>, CoreRepositoryError> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| CoreRepositoryError::Unexpected)?;

        let mut ciphertext =
            serde_json::to_vec(response).map_err(|_| CoreRepositoryError::Unexpected)?;
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(record_id),
                &mut ciphertext,
            )
            .map_err(|_| CoreRepositoryError::Unexpected)?;

        let mut stored = nonce.to_vec();
        stored.extend(ciphertext);
        Ok(stored)
    }

    pub(crate) fn decrypt(
        &self,
        record_id: &str,
        mut stored: Vec<u8>,
    ) -> Result<PaymentCreated, CoreRepositoryError> {
        let (nonce, ciphertext) = stored
            .split_at_mut_checked(NONCE_LEN)
            .ok_or(CoreRepositoryError::Unexpected)?;
        let nonce =
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| CoreRepositoryError::Unexpected)?;

        let plaintext = self
            .0
            .open_in_place(nonce, Aad::from(record_id), ciphertext)
            .map_err(|_| CoreRepositoryError::Unexpected)?;
        serde_json::from_slice(plaintext).map_err(|_| CoreRepositoryError::Unexpected)
    }
}
