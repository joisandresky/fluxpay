#[derive(Debug, thiserror::Error)]
#[error("session token generation failed")]
pub struct SessionTokenGenerationError;

pub trait SessionTokenizer: Send + Sync {
    fn generate(&self) -> Result<String, SessionTokenGenerationError>;
    fn hash(&self, token: &str) -> String;
}
