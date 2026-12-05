use axum::{Json, extract::FromRequest};
use serde::de::DeserializeOwned;

use crate::errors::ApiError;

pub struct ReqJson<T>(pub T);

impl<S, T> FromRequest<S> for ReqJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(payload) = Json::<T>::from_request(req, state).await?;
        Ok(Self(payload))
    }
}
