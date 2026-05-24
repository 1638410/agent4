use thiserror::Error;

#[derive(Error, Debug)]
pub enum Agent4Error {
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Bad request: {0}")]
    BadRequest(String),
    #[error("Internal error: {0}")]
    Internal(String),
    #[error("Model error: {0}")]
    ModelError(String),
    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
}

impl axum::response::IntoResponse for Agent4Error {
    fn into_response(self) -> axum::response::Response {
        let (status, message) = match &self {
            Agent4Error::NotFound(msg) => (axum::http::StatusCode::NOT_FOUND, msg.clone()),
            Agent4Error::BadRequest(msg) => (axum::http::StatusCode::BAD_REQUEST, msg.clone()),
            Agent4Error::Internal(msg) => {
                (axum::http::StatusCode::INTERNAL_SERVER_ERROR, msg.clone())
            }
            Agent4Error::ModelError(msg) => (axum::http::StatusCode::BAD_GATEWAY, msg.clone()),
            Agent4Error::Serde(e) => (axum::http::StatusCode::BAD_REQUEST, e.to_string()),
            Agent4Error::Io(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            Agent4Error::Http(e) => (axum::http::StatusCode::BAD_GATEWAY, e.to_string()),
        };
        let body = serde_json::json!({ "error": { "message": message, "type": "error" } });
        (status, axum::Json(body)).into_response()
    }
}

pub type Result<T> = std::result::Result<T, Agent4Error>;
