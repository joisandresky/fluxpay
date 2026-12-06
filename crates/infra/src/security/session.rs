use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use fluxpay_core::application::ports::session_tokenizer::{
    SessionTokenGenerationError, SessionTokenizer,
};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

pub struct Sha256SessionTokenizer;

impl SessionTokenizer for Sha256SessionTokenizer {
    fn generate(&self) -> Result<String, SessionTokenGenerationError> {
        let mut bytes = [0_u8; 32];
        OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(|_| SessionTokenGenerationError)?;
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn hash(&self, token: &str) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
    }
}
