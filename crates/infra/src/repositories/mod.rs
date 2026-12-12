use fluxpay_core::application::errors::CoreRepositoryError;

pub mod pg_user_repo;
pub mod pg_session_repo;
pub mod pg_merchant_repo;

pub fn map_sqlx_error(
    error: sqlx::Error,
    expected_unique_constraint: Option<&str>,
) -> CoreRepositoryError {
    match error {
        sqlx::Error::Database(db)
            if db.code().as_deref() == Some("23505")
                && expected_unique_constraint
                    .is_some_and(|constraint| db.constraint() == Some(constraint)) =>
        {
            CoreRepositoryError::Conflict
        }
        sqlx::Error::PoolTimedOut
        | sqlx::Error::PoolClosed
        | sqlx::Error::Io(_)
        | sqlx::Error::Tls(_) => CoreRepositoryError::Unavailable,
        sqlx::Error::Database(db) if db.code().is_some_and(|code| code.starts_with("08")) => {
            CoreRepositoryError::Unavailable
        }
        _ => CoreRepositoryError::Unexpected,
    }
}
pub mod pg_api_key_repo;
pub mod pg_payment_repo;
pub mod pg_provider_jobs;
