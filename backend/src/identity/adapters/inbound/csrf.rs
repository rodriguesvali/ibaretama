use axum::http::{HeaderMap, header};
use subtle::ConstantTimeEq;

use crate::shared::problem::{ApiError, ProblemDetails, extract_request_id};

pub const CSRF_HEADER_NAME: &str = "x-csrf-token";

pub fn verify_csrf(
    headers: &HeaderMap,
    expected_token: &str,
    allowed_origins: &[String],
) -> Result<(), ApiError> {
    let request_id = extract_request_id(headers);

    if let Some(origin_header) = headers.get(header::ORIGIN) {
        let origin = origin_header.to_str().unwrap_or_default().trim();
        let origin_allowed = allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin));
        if !origin_allowed {
            return Err(ProblemDetails::forbidden("Request origin is not allowed.")
                .with_request_id(request_id)
                .into());
        }
    }

    let provided = headers
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();

    let expected_bytes = expected_token.as_bytes();
    let provided_bytes = provided.as_bytes();

    let matches = !expected_bytes.is_empty()
        && expected_bytes.len() == provided_bytes.len()
        && bool::from(expected_bytes.ct_eq(provided_bytes));

    if !matches {
        return Err(ProblemDetails::forbidden("Invalid or missing CSRF token.")
            .with_request_id(request_id)
            .into());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::{CSRF_HEADER_NAME, verify_csrf};

    #[test]
    fn accepts_matching_token_and_allowed_origin() {
        let mut headers = HeaderMap::new();
        headers.insert(CSRF_HEADER_NAME, HeaderValue::from_static("token-xyz"));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:4200"),
        );

        assert!(verify_csrf(&headers, "token-xyz", &["http://localhost:4200".into()]).is_ok());
    }

    #[test]
    fn rejects_missing_or_mismatched_token_and_disallowed_origin() {
        let origins = vec!["http://localhost:4200".to_string()];

        let empty = HeaderMap::new();
        assert!(verify_csrf(&empty, "token-xyz", &origins).is_err());

        let mut wrong_token = HeaderMap::new();
        wrong_token.insert(CSRF_HEADER_NAME, HeaderValue::from_static("wrong"));
        assert!(verify_csrf(&wrong_token, "token-xyz", &origins).is_err());

        let mut bad_origin = HeaderMap::new();
        bad_origin.insert(CSRF_HEADER_NAME, HeaderValue::from_static("token-xyz"));
        bad_origin.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert!(verify_csrf(&bad_origin, "token-xyz", &origins).is_err());
    }
}
