use argon2::{Argon2, PasswordHasher as _, password_hash::SaltString};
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
}
