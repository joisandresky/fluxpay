use std::sync::Arc;

use axum::http::HeaderValue;
use fluxpay_core::application::usecase::{
    analytics_uc::AnalyticsUsecase, api_key_uc::ApiKeyUsecase, checkout_uc::CheckoutUsecase,
    ledger_uc::LedgerUsecase, merchant_uc::MerchantUsecase, ops_uc::OpsUsecase,
    payment_uc::PaymentUsecase, payout_uc::PayoutUsecase, provider_inbox_uc::ProviderInboxUsecase,
    refund_uc::RefundUsecase, routing_uc::RoutingUsecase, settlement_uc::SettlementUsecase,
    user_uc::UserUsecase, webhook_uc::WebhookUsecase,
};
use fluxpay_infra::{
    merchant_routing::MerchantRouting,
    provider_callbacks::PgProviderInbox,
    provider_routing::ProviderRouting,
    repositories::{
        pg_analytics_repo::PgAnalyticsRepository, pg_api_key_repo::PgApiKeyRepository,
        pg_checkout_repo::PgCheckoutRepository, pg_ledger::PgLedgerRepository,
        pg_merchant_repo::PgMerchantRepository, pg_ops::PgOpsRepository,
        pg_payment_repo::PgPaymentRepository, pg_payouts::PgPayoutRepository,
        pg_provider_jobs::PgProviderJobs, pg_refunds::PgRefundRepository,
        pg_routing::PgRoutingRepository, pg_session_repo::PgSessionRepository,
        pg_settlements::PgSettlementRepository, pg_user_repo::PgUserRepository,
        pg_webhooks::PgWebhookRepository,
    },
    security::{password_hashing::Argon2PasswordHasher, session::Sha256SessionTokenizer},
};
use sqlx::PgPool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorRole {
    Admin,
    Viewer,
}

#[derive(Clone, Debug)]
pub struct OperatorCredential {
    pub actor: String,
    pub role: OperatorRole,
    pub token_hash: [u8; 32],
}

#[derive(Clone)]
pub struct AppState {
    pub db_pool: PgPool,
    pub app_env: String,
    pub trusted_origins: Vec<HeaderValue>,
    pub operator_token_hash: Option<[u8; 32]>,
    pub operator_credentials: Vec<OperatorCredential>,
    pub user_uc: Arc<UserUsecase>,
    pub merchant_uc: Arc<MerchantUsecase>,
    pub api_key_uc: Arc<ApiKeyUsecase>,
    pub payment_uc: Arc<PaymentUsecase>,
    pub checkout_uc: Arc<CheckoutUsecase>,
    pub refund_uc: Arc<RefundUsecase>,
    pub payout_uc: Arc<PayoutUsecase>,
    pub ledger_uc: Arc<LedgerUsecase>,
    pub settlement_uc: Arc<SettlementUsecase>,
    pub webhook_uc: Arc<WebhookUsecase>,
    pub ops_uc: Arc<OpsUsecase>,
    pub inbox_uc: Arc<ProviderInboxUsecase>,
    pub analytics_uc: Arc<AnalyticsUsecase>,
    pub routing_uc: Arc<RoutingUsecase>,
    pub provider_routing: Arc<ProviderRouting>,
    pub provider_jobs: Arc<PgProviderJobs>,
}

impl AppState {
    pub fn new(
        db_pool: &PgPool,
        app_env: &str,
        trusted_origins: Vec<HeaderValue>,
        checkout_base_url: &str,
        idempotency_encryption_key: [u8; 32],
        provider_routing: ProviderRouting,
    ) -> Self {
        Self::new_with_config(
            db_pool,
            app_env,
            trusted_origins,
            checkout_base_url,
            idempotency_encryption_key,
            provider_routing,
            0,
            Vec::new(),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_config(
        db_pool: &PgPool,
        app_env: &str,
        trusted_origins: Vec<HeaderValue>,
        checkout_base_url: &str,
        idempotency_encryption_key: [u8; 32],
        provider_routing: ProviderRouting,
        fee_bps: i32,
        webhook_allowed_origins: Vec<String>,
        operator_token_hash: Option<[u8; 32]>,
    ) -> Self {
        Self::new_with_config_and_keys(
            db_pool,
            app_env,
            trusted_origins,
            checkout_base_url,
            idempotency_encryption_key,
            &[],
            provider_routing,
            fee_bps,
            webhook_allowed_origins,
            operator_token_hash,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_config_and_keys(
        db_pool: &PgPool,
        app_env: &str,
        trusted_origins: Vec<HeaderValue>,
        checkout_base_url: &str,
        idempotency_encryption_key: [u8; 32],
        previous_encryption_keys: &[[u8; 32]],
        provider_routing: ProviderRouting,
        fee_bps: i32,
        webhook_allowed_origins: Vec<String>,
        operator_token_hash: Option<[u8; 32]>,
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
            Arc::new(PgPaymentRepository::new_with_previous_keys(
                db_pool.clone(),
                idempotency_encryption_key,
                previous_encryption_keys,
            )),
            session_tokenizer.clone(),
            checkout_base_url,
            fee_bps,
        ));
        let routing = Arc::new(provider_routing);
        let checkout_uc = Arc::new(CheckoutUsecase::new(
            Arc::new(PgCheckoutRepository::new(db_pool.clone(), routing.clone())),
            session_tokenizer.clone(),
            Arc::new(MerchantRouting::new(db_pool.clone(), routing.clone())),
        ));
        let routing_uc = Arc::new(RoutingUsecase::new(Arc::new(PgRoutingRepository::new(
            db_pool.clone(),
            routing.clone(),
        ))));
        let refund_uc = Arc::new(RefundUsecase::new(Arc::new(PgRefundRepository::new(
            db_pool.clone(),
        ))));
        let payout_uc = Arc::new(PayoutUsecase::new(Arc::new(PgPayoutRepository::new(
            db_pool.clone(),
            routing.clone(),
        ))));
        let ledger_uc = Arc::new(LedgerUsecase::new(Arc::new(PgLedgerRepository::new(
            db_pool.clone(),
        ))));
        let settlement_uc = Arc::new(SettlementUsecase::new(Arc::new(
            PgSettlementRepository::new(db_pool.clone()),
        )));
        let webhook_uc = Arc::new(WebhookUsecase::new(
            Arc::new(PgWebhookRepository::new_with_previous_keys(
                db_pool.clone(),
                idempotency_encryption_key,
                previous_encryption_keys,
            )),
            session_tokenizer,
            webhook_allowed_origins,
        ));
        let ops_uc = Arc::new(OpsUsecase::new(Arc::new(PgOpsRepository::new(
            db_pool.clone(),
            routing.clone(),
        ))));
        let inbox_uc = Arc::new(ProviderInboxUsecase::new(Arc::new(PgProviderInbox::new(
            db_pool.clone(),
            routing.clone(),
        ))));
        let analytics_uc = Arc::new(AnalyticsUsecase::new(Arc::new(PgAnalyticsRepository::new(
            db_pool.clone(),
        ))));
        let merchant_uc = Arc::new(MerchantUsecase::new(merchant_repo, user_repo));

        Self {
            db_pool: db_pool.clone(),
            provider_routing: routing,
            provider_jobs: Arc::new(PgProviderJobs::new(db_pool.clone())),
            app_env: app_env.to_owned(),
            trusted_origins,
            operator_token_hash,
            operator_credentials: Vec::new(),
            user_uc,
            merchant_uc,
            api_key_uc,
            payment_uc,
            checkout_uc,
            refund_uc,
            payout_uc,
            ledger_uc,
            settlement_uc,
            webhook_uc,
            ops_uc,
            inbox_uc,
            analytics_uc,
            routing_uc,
        }
    }
}
