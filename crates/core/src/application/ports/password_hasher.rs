#[derive(Debug, thiserror::Error)]
#[error("password hashing failed")]
pub struct PasswordHashingError;

pub trait PasswordHasher: Send + Sync {
    fn hash(&self, password: &str) -> Result<String, PasswordHashingError>;
}
