use argon2::{Argon2, PasswordHasher as _, PasswordVerifier, password_hash::SaltString};
use fluxpay_core::application::ports::password_hasher::{PasswordHasher, PasswordHashingError};
use rand_core::OsRng;

pub struct Argon2PasswordHasher;

impl PasswordHasher for Argon2PasswordHasher {
    fn hash(&self, password: &str) -> Result<String, PasswordHashingError> {
        let salt = SaltString::generate(&mut OsRng);

        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|password_hash| password_hash.to_string())
            .map_err(|_| PasswordHashingError)
    }

    fn verify(&self, password: &str, hash: &str) -> Result<bool, PasswordHashingError> {
        let parsed_hash = argon2::PasswordHash::new(hash).map_err(|_| PasswordHashingError)?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .is_ok())
    }
}
