use std::sync::Arc;

use crate::{
    application::{
        errors::CoreUsecaseError,
        ports::{
            api_key_repo::ApiKeyRepository, merchant_repo::MerchantRepository,
            session_tokenizer::SessionTokenizer,
        },
    },
    domain::api_key::{ApiKey, NewApiKey},
};

use super::merchant_access::require_merchant_owner;

const SCOPES: [&str; 8] = [
    "payments:read",
    "payments:write",
    "refunds:read",
    "refunds:write",
    "balances:read",
    "payouts:read",
    "payouts:write",
    "webhooks:manage",
];

pub struct ApiKeyUsecase {
    keys: Arc<dyn ApiKeyRepository>,
    merchants: Arc<dyn MerchantRepository>,
    tokenizer: Arc<dyn SessionTokenizer>,
}

impl ApiKeyUsecase {
    pub fn new(
        keys: Arc<dyn ApiKeyRepository>,
        merchants: Arc<dyn MerchantRepository>,
        tokenizer: Arc<dyn SessionTokenizer>,
    ) -> Self {
        Self {
            keys,
            merchants,
            tokenizer,
        }
    }

    pub async fn create(
        &self,
        merchant_id: &str,
        actor_id: &str,
        mut scopes: Vec<String>,
    ) -> Result<(ApiKey, String), CoreUsecaseError> {
        require_merchant_owner(self.merchants.as_ref(), merchant_id, actor_id).await?;

        if scopes.is_empty()
            || scopes.len() > SCOPES.len()
            || scopes.iter().any(|scope| !SCOPES.contains(&scope.as_str()))
        {
            return Err(CoreUsecaseError::InvalidApiKeyScopes);
        }

        scopes.sort_unstable();
        if scopes.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(CoreUsecaseError::InvalidApiKeyScopes);
        }

        let id = ulid::Ulid::generate().to_string();
        let prefix = format!("fp_test_{id}");
        let token = format!("{prefix}.{}", self.tokenizer.generate()?);
        let key = NewApiKey {
            id,
            prefix,
            key_hash: self.tokenizer.hash(&token),
            scopes,
        };

        let metadata = self
            .keys
            .create(merchant_id, actor_id, &key)
            .await?
            .ok_or(CoreUsecaseError::NotFound)?;

        Ok((metadata, token))
    }

    pub async fn list(
        &self,
        merchant_id: &str,
        actor_id: &str,
    ) -> Result<Vec<ApiKey>, CoreUsecaseError> {
        require_merchant_owner(self.merchants.as_ref(), merchant_id, actor_id).await?;
        Ok(self.keys.list(merchant_id, actor_id).await?)
    }

    pub async fn revoke(
        &self,
        merchant_id: &str,
        actor_id: &str,
        key_id: &str,
    ) -> Result<(), CoreUsecaseError> {
        require_merchant_owner(self.merchants.as_ref(), merchant_id, actor_id).await?;

        if !self.keys.revoke(merchant_id, actor_id, key_id).await? {
            return Err(CoreUsecaseError::NotFound);
        }
        Ok(())
    }

    pub async fn authorize(
        &self,
        token: &str,
        required_scope: &str,
    ) -> Result<ApiKey, CoreUsecaseError> {
        let hash = self.tokenizer.hash(token);
        let key = self
            .keys
            .find_active_by_hash(&hash)
            .await?
            .ok_or(CoreUsecaseError::InvalidCredentials)?;

        if !key.scopes.iter().any(|scope| scope == required_scope) {
            return Err(CoreUsecaseError::Forbidden);
        }

        Ok(key)
    }
}
