use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct SuccessResponse<T> {
    #[serde(skip)]
    status: StatusCode,
    success: bool,
    data: T,
}

impl<T> SuccessResponse<T> {
    pub fn new(data: T) -> Self {
        Self {
            status: StatusCode::OK,
            success: true,
            data,
        }
    }

    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }
}

impl<T: Serialize> IntoResponse for SuccessResponse<T> {
    fn into_response(self) -> Response {
        let status = self.status;
        let mut response = Json(self).into_response();

        if response.status() == StatusCode::OK {
            *response.status_mut() = status;
        }

        response
    }
}
