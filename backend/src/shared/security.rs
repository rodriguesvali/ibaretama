use std::time::Duration;

use axum::{
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::shared::{
    problem::{ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
};

/// DAT-05: Content-Security-Policy compatible with Google Identity Services (GIS), Google Fonts, and Angular Material.
/// Disallows framing (`frame-ancestors 'none'`), objects, and untrusted script origins.
pub const GIS_COMPATIBLE_CSP: &str = "default-src 'self'; script-src 'self' https://accounts.google.com/gsi/client; frame-src 'self' https://accounts.google.com/gsi/; connect-src 'self' https://accounts.google.com/gsi/; style-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/style https://fonts.googleapis.com; img-src 'self' data: https:; font-src 'self' data: https://fonts.gstatic.com; object-src 'none'; base-uri 'self'; frame-ancestors 'none'";

pub const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), payment=()";
pub const HSTS_VALUE: &str = "max-age=31536000; includeSubDomains";

#[derive(Debug, Clone, Copy)]
pub struct SecurityHeadersConfig {
    /// DAT-05: HSTS is sent ONLY after TLS is active (`cookie_secure == true` / production HTTPS).
    pub enable_hsts: bool,
}

pub async fn security_headers_middleware(
    State(cfg): State<SecurityHeadersConfig>,
    req: Request,
    next: Next,
) -> Response {
    let mut response = next.run(req).await;
    let headers = response.headers_mut();

    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("nosniff"));
    headers
        .entry(header::X_FRAME_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("DENY"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert_with(|| HeaderValue::from_static("strict-origin-when-cross-origin"));
    headers
        .entry(HeaderName::from_static("permissions-policy"))
        .or_insert_with(|| HeaderValue::from_static(PERMISSIONS_POLICY));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert_with(|| HeaderValue::from_static(GIS_COMPATIBLE_CSP));

    if cfg.enable_hsts {
        headers
            .entry(header::STRICT_TRANSPORT_SECURITY)
            .or_insert_with(|| HeaderValue::from_static(HSTS_VALUE));
    }

    response
}

/// DAT-05 baseline API rate limiter:
/// - 60 reads/min/IP
/// - 30 mutations/min/session (falling back to IP when unauthenticated)
///
/// Health endpoints and server-to-server webhooks are excluded (webhooks enforce their own dedicated limiter).
#[derive(Clone)]
pub struct ApiRateLimitState {
    pub read_limiter: FixedWindowRateLimiter,
    pub mutation_limiter: FixedWindowRateLimiter,
}

impl Default for ApiRateLimitState {
    fn default() -> Self {
        Self {
            read_limiter: FixedWindowRateLimiter::new(60, Duration::from_secs(60)),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
        }
    }
}

pub async fn api_rate_limit_middleware(
    State(state): State<ApiRateLimitState>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    // Skip health probes and signed server-to-server webhooks (they have dedicated limiters)
    if path.starts_with("/health/") || path.starts_with("/api/v1/webhooks/") {
        return next.run(req).await;
    }
    // Only rate-limit /api/v1/* endpoints here (static/OG routes handled by CDN/Caddy)
    if !path.starts_with("/api/v1/") {
        return next.run(req).await;
    }

    let method = req.method();
    let headers = req.headers();
    let request_id = extract_request_id(headers);
    let ip = extract_client_ip(headers);

    let check = if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        state.read_limiter.check(&format!("read:ip:{ip}"))
    } else {
        let mut_key = extract_session_cookie_id(headers)
            .map(|sid| format!("mut:sid:{sid}"))
            .unwrap_or_else(|| format!("mut:ip:{ip}"));
        state.mutation_limiter.check(&mut_key)
    };

    if let Err(retry_after) = check {
        let mut resp = ProblemDetails::too_many_requests(
            "Limite temporario de requisicoes excedido. Aguarde antes de tentar novamente.",
        )
        .with_request_id(request_id)
        .into_response();
        if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, val);
        }
        return resp;
    }

    next.run(req).await
}

fn extract_client_ip(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("cf-connecting-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("direct")
        .to_string()
}

fn extract_session_cookie_id(headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("ibaretama_sid=") {
            let v = val.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gis_csp_permits_google_identity_and_blocks_framing_and_objects() {
        assert!(GIS_COMPATIBLE_CSP.contains("https://accounts.google.com/gsi/client"));
        assert!(GIS_COMPATIBLE_CSP.contains("https://fonts.googleapis.com"));
        assert!(GIS_COMPATIBLE_CSP.contains("https://fonts.gstatic.com"));
        assert!(GIS_COMPATIBLE_CSP.contains("frame-ancestors 'none'"));
        assert!(GIS_COMPATIBLE_CSP.contains("object-src 'none'"));
    }
}
