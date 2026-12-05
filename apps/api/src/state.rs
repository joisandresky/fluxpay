use std::sync::Arc;

use fluxpay_core::application::usecase::user_uc::UserUsecase;
use fluxpay_infra::{
    repositories::pg_user_repo::PgUserRepository, security::password_hashing::Argon2PasswordHasher,
};
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub user_uc: Arc<UserUsecase>,
}

impl AppState {
    pub fn new(db_pool: &PgPool) -> Self {
        let password_hasher = Arc::new(Argon2PasswordHasher {});
        let user_repo = Arc::new(PgUserRepository::new(db_pool));

        let user_uc = Arc::new(UserUsecase::new(user_repo, password_hasher));

        Self { user_uc }
    }
}
