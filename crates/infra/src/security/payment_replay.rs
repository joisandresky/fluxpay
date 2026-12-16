use fluxpay_core::{application::errors::CoreRepositoryError, domain::payment::PaymentCreated};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};

pub(crate) struct PaymentReplayCipher {
    current: LessSafeKey,
    previous: Vec<LessSafeKey>,
}

impl PaymentReplayCipher {
    pub(crate) fn new_with_previous(key: [u8; 32], previous_keys: &[[u8; 32]]) -> Self {
        let current = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &key).expect("AES-256 requires a 32-byte key"),
        );
        let previous = previous_keys
            .iter()
            .map(|key| {
                LessSafeKey::new(
                    UnboundKey::new(&AES_256_GCM, key)
                        .expect("AES-256 requires a 32-byte previous key"),
                )
            })
            .collect();
        Self { current, previous }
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
        self.current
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
        stored: Vec<u8>,
    ) -> Result<PaymentCreated, CoreRepositoryError> {
        if let Ok(value) = decrypt_with(&self.current, record_id, stored.clone()) {
            return Ok(value);
        }
        for key in &self.previous {
            if let Ok(value) = decrypt_with(key, record_id, stored.clone()) {
                return Ok(value);
            }
        }
        Err(CoreRepositoryError::Unexpected)
    }
}

fn decrypt_with(
    key: &LessSafeKey,
    record_id: &str,
    mut stored: Vec<u8>,
) -> Result<PaymentCreated, CoreRepositoryError> {
    let (nonce, ciphertext) = stored
        .split_at_mut_checked(NONCE_LEN)
        .ok_or(CoreRepositoryError::Unexpected)?;
    let nonce =
        Nonce::try_assume_unique_for_key(nonce).map_err(|_| CoreRepositoryError::Unexpected)?;
    let plaintext = key
        .open_in_place(nonce, Aad::from(record_id), ciphertext)
        .map_err(|_| CoreRepositoryError::Unexpected)?;
    serde_json::from_slice(plaintext).map_err(|_| CoreRepositoryError::Unexpected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use fluxpay_core::domain::payment::{CaptureMode, Currency, PaymentCreated};

    fn response(order: &str) -> PaymentCreated {
        PaymentCreated {
            id: "pay-1".into(),
            order_ref: order.into(),
            amount: 1000,
            currency: Currency::Idr,
            capture_mode: CaptureMode::Automatic,
            status: "REQUIRES_PAYMENT".into(),
            checkout_url: "http://localhost/checkout/token".into(),
            expires_at: Utc::now(),
            version: 1,
        }
    }

    #[test]
    fn rotated_key_ring_decrypts_old_replay_records() {
        let old_key = [3u8; 32];
        let new_key = [4u8; 32];
        let old_cipher = PaymentReplayCipher::new_with_previous(old_key, &[]);
        let old_payload = old_cipher
            .encrypt("record-1", &response("old-order"))
            .unwrap();
        let rotated = PaymentReplayCipher::new_with_previous(new_key, &[old_key]);
        assert_eq!(
            rotated
                .decrypt("record-1", old_payload.clone())
                .unwrap()
                .order_ref,
            "old-order"
        );
        let new_payload = rotated.encrypt("record-2", &response("new-order")).unwrap();
        assert_eq!(
            rotated
                .decrypt("record-2", new_payload.clone())
                .unwrap()
                .order_ref,
            "new-order"
        );
        assert!(old_cipher.decrypt("record-2", new_payload).is_err());
    }
}
