//! Error answers of the interface and of the pages.

use axum::extract::rejection::BytesRejection;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use nf_sync::wire::{ErrorAnswer, ErrorCode, ErrorDetail};

use crate::json;
use crate::pages;

/// An error under `/v1`.
pub(crate) enum ApiError {
    Answer(StatusCode, ErrorDetail),
    SlowDown { seconds: i64 },
    Internal(anyhow::Error),
}

impl ApiError {
    fn new(status: StatusCode, code: ErrorCode, message: &str) -> Self {
        Self::Answer(
            status,
            ErrorDetail {
                code,
                message: message.to_owned(),
                current: None,
            },
        )
    }

    pub(crate) fn invalid(message: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::Invalid, message)
    }

    pub(crate) fn signed_out() -> Self {
        let message = "This computer is signed out. Sign in again.";
        Self::new(StatusCode::UNAUTHORIZED, ErrorCode::SignedOut, message)
    }

    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, "Not found.")
    }

    pub(crate) fn key_changed() -> Self {
        let message = "The account has another key.";
        Self::new(StatusCode::CONFLICT, ErrorCode::KeyChanged, message)
    }

    pub(crate) fn version(current: u64) -> Self {
        Self::Answer(
            StatusCode::CONFLICT,
            ErrorDetail {
                code: ErrorCode::Version,
                message: "Another computer saved this document first.".to_owned(),
                current: Some(current),
            },
        )
    }

    pub(crate) fn join_state() -> Self {
        let message = "This request is at another step.";
        Self::new(StatusCode::CONFLICT, ErrorCode::JoinState, message)
    }

    pub(crate) fn full(message: &str) -> Self {
        Self::new(StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full, message)
    }
}

impl From<BytesRejection> for ApiError {
    fn from(rejection: BytesRejection) -> Self {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            let message = "This is larger than the server takes.";
            Self::new(StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLarge, message)
        } else {
            Self::invalid("The request ended too early.")
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Internal(error.into())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self::Internal(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Answer(status, detail) => (status, detail),
            Self::SlowDown { seconds } => {
                let detail = ErrorDetail {
                    code: ErrorCode::SlowDown,
                    message: format!("Too many requests. Wait {seconds} seconds."),
                    current: None,
                };
                let answer = json(
                    StatusCode::TOO_MANY_REQUESTS,
                    &ErrorAnswer { error: detail },
                );
                return ([(header::RETRY_AFTER, HeaderValue::from(seconds))], answer)
                    .into_response();
            }
            Self::Internal(error) => {
                tracing::error!("{error:#}");
                let detail = ErrorDetail {
                    code: ErrorCode::Unknown,
                    message: "The server has a problem. Its log says more.".to_owned(),
                    current: None,
                };
                (StatusCode::INTERNAL_SERVER_ERROR, detail)
            }
        };
        json(status, &ErrorAnswer { error })
    }
}

/// An unexpected error while a page is made. Expected ones are pages of their
/// own.
pub(crate) struct PageError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for PageError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for PageError {
    fn into_response(self) -> Response {
        tracing::error!("{:#}", self.0);
        pages::server_problem().into_response()
    }
}
