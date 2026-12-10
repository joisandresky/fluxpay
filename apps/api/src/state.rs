use std::sync::Arc;

use axum::http::HeaderValue;
use fluxpay_core::application::usecase::{
    api_key_uc::ApiKeyUsecase, merchant_uc::MerchantUsecase, payment_uc::PaymentUsecase,
    user_uc::UserUsecase,
};
use fluxpay_infra::{
    provider_routing::ProviderRouting,
    repositories::{
        pg_api_key_repo::PgApiKeyRepository, pg_merchant_repo::PgMerchantRepository,
        pg_payment_repo::PgPaymentRepository, pg_session_repo::PgSessionRepository,
        pg_user_repo::PgUserRepository,
    },
    security::{password_hashing::Argon2PasswordHasher, session::Sha256SessionTokenizer},
};
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub app_env: String,
    pub trusted_origins: Vec<HeaderValue>,
    pub user_uc: Arc<UserUsecase>,
    pub merchant_uc: Arc<MerchantUsecase>,
    pub api_key_uc: Arc<ApiKeyUsecase>,
    pub payment_uc: Arc<PaymentUsecase>,
    pub provider_routing: Arc<ProviderRouting>,
}

impl AppState {
    pub fn new(
        db_pool: &PgPool,
        app_env: &str,
        trusted_origins: Vec<HeaderValue>,
        checkout_base_url: &str,
        idempotency_encryption_key: [u8; 32],
    ) -> Self {
        let password_hasher = Arc::new(Argon2PasswordHasher {});
        let session_tokenizer = Arc::new(Sha256SessionTokenizer {});

        let user_repo = Arc::new(PgUserRepository::new(db_pool));
        let session_repo = Arc::new(PgSessionRepository::new(db_pool));
        let merchant_repo = Arc::new(PgMerchantRepository::new(db_pool));

        let user_uc = Arc::new(UserUsecase::new(
            user_repo.clone(),
            session_repo,
            merchant_repo.clone(),
            password_hasher,
            session_tokenizer.clone(),
        ));

        let api_key_uc = Arc::new(ApiKeyUsecase::new(
            Arc::new(PgApiKeyRepository::new(db_pool.clone())),
            merchant_repo.clone(),
            session_tokenizer.clone(),
        ));

        let payment_uc = Arc::new(PaymentUsecase::new(
            Arc::new(PgPaymentRepository::new(
                db_pool.clone(),
                idempotency_encryption_key,
            )),
            session_tokenizer,
            checkout_base_url,
        ));
        let merchant_uc = Arc::new(MerchantUsecase::new(merchant_repo, user_repo));

        Self {
            app_env: app_env.to_owned(),
            trusted_origins,
            user_uc,
            merchant_uc,
            api_key_uc,
            payment_uc,
            provider_routing: Arc::default(),
        }
    }
}
