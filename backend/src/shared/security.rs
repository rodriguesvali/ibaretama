use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, header},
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

/// Verified client IP injected into request extensions by `api_rate_limit_middleware`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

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
    let path = req.uri().path();
    let is_private_api = path.starts_with("/api/v1/admin/")
        || path == "/api/v1/me"
        || path.starts_with("/api/v1/me/")
        || path.starts_with("/api/v1/auth/")
        || path.starts_with("/api/v1/checkout/")
        || path.starts_with("/api/v1/cart");

    let mut response = next.run(req).await;
    let headers = response.headers_mut();

    // ADR-031 / DAT-05: guarantee authenticated/admin/cart responses are never cached by CDN/browser.
    if is_private_api {
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert_with(|| HeaderValue::from_static("no-store"));
    }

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
/// - 30 mutations/min/IP (authenticated per-user limits are enforced after session validation inside handlers)
///
/// Raw unvalidated session cookies are NEVER used as rate-limit keys (prevents bypass & bucket flooding).
/// Health endpoints and server-to-server webhooks are excluded (webhooks enforce their own dedicated limiter).
#[derive(Clone)]
pub struct ApiRateLimitState {
    pub read_limiter: FixedWindowRateLimiter,
    pub mutation_limiter: FixedWindowRateLimiter,
    /// When `false` (production), proxy headers without a verified trusted peer `ConnectInfo` are ignored.
    pub trust_headers_without_peer: bool,
}

impl Default for ApiRateLimitState {
    fn default() -> Self {
        Self::new(false)
    }
}

impl ApiRateLimitState {
    pub fn new(trust_headers_without_peer: bool) -> Self {
        Self {
            read_limiter: FixedWindowRateLimiter::new(60, Duration::from_secs(60)),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
            trust_headers_without_peer,
        }
    }
}

pub async fn api_rate_limit_middleware(
    State(state): State<ApiRateLimitState>,
    mut req: Request,
    next: Next,
) -> Response {
    let is_api = req.uri().path().starts_with("/api/v1/");
    // Only process /api/v1/* endpoints here (static/OG routes handled by CDN/Caddy)
    if !is_api {
        return next.run(req).await;
    }
    let is_webhook = req.uri().path().starts_with("/api/v1/webhooks/");

    let peer_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());
    let ip = extract_client_ip(req.headers(), peer_ip, state.trust_headers_without_peer);
    req.extensions_mut().insert(ClientIp(ip.clone()));

    // Skip rate-limit throttling on signed server-to-server webhooks (they have dedicated limiters)
    if is_webhook {
        return next.run(req).await;
    }

    let method = req.method();
    let request_id = extract_request_id(req.headers());

    let check = if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        state.read_limiter.check(&format!("read:ip:{ip}"))
    } else {
        state.mutation_limiter.check(&format!("mut:ip:{ip}"))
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

/// Extracts the verified client IP using trusted proxy boundaries (Caddy RFC1918 + Cloudflare edges).
/// Untrusted direct peers cannot spoof `CF-Connecting-IP` or `X-Forwarded-For`.
pub fn extract_client_ip(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trust_headers_without_peer: bool,
) -> String {
    match peer_ip {
        Some(addr) if is_trusted_proxy(addr) => {
            extract_from_proxy_headers(headers).unwrap_or_else(|| addr.to_string())
        }
        Some(addr) => addr.to_string(),
        None if trust_headers_without_peer => {
            extract_from_proxy_headers(headers).unwrap_or_else(|| "direct".to_string())
        }
        None => "direct".to_string(),
    }
}

/// Reads the verified `ClientIp` inserted by `api_rate_limit_middleware` (falls back fail-closed to `"direct"`).
pub fn resolve_request_client_ip(client_ip: Option<&ClientIp>) -> &str {
    client_ip.map_or("direct", |ip| ip.0.as_str())
}

fn extract_from_proxy_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(cf_ip) = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|s| s.parse::<IpAddr>().ok())
    {
        return Some(cf_ip.to_string());
    }

    // Walk X-Forwarded-For from right to left and return the first untrusted valid IP.
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        let mut last_valid = None;
        for token in xff.split(',').rev() {
            let trimmed = token.trim();
            if let Ok(ip) = trimmed.parse::<IpAddr>() {
                if !is_trusted_proxy(ip) {
                    return Some(ip.to_string());
                }
                last_valid = Some(ip.to_string());
            }
        }
        if last_valid.is_some() {
            return last_valid;
        }
    }

    None
}

fn is_trusted_proxy(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_trusted_v4(v4),
        IpAddr::V6(v6) => is_trusted_v6(v6),
    }
}

fn is_trusted_v4(ip: Ipv4Addr) -> bool {
    let raw = u32::from(ip);
    const CIDRS: &[(Ipv4Addr, u8)] = &[
        // Loopback + RFC1918 container networks
        (Ipv4Addr::new(127, 0, 0, 0), 8),
        (Ipv4Addr::new(10, 0, 0, 0), 8),
        (Ipv4Addr::new(172, 16, 0, 0), 12),
        (Ipv4Addr::new(192, 168, 0, 0), 16),
        // Official Cloudflare IPv4 proxy ranges (ADR-031)
        (Ipv4Addr::new(103, 21, 244, 0), 22),
        (Ipv4Addr::new(103, 22, 200, 0), 22),
        (Ipv4Addr::new(103, 31, 4, 0), 22),
        (Ipv4Addr::new(104, 16, 0, 0), 13),
        (Ipv4Addr::new(104, 24, 0, 0), 14),
        (Ipv4Addr::new(108, 162, 192, 0), 18),
        (Ipv4Addr::new(131, 0, 72, 0), 22),
        (Ipv4Addr::new(141, 101, 64, 0), 18),
        (Ipv4Addr::new(162, 158, 0, 0), 15),
        (Ipv4Addr::new(172, 64, 0, 0), 13),
        (Ipv4Addr::new(173, 245, 48, 0), 20),
        (Ipv4Addr::new(188, 114, 96, 0), 20),
        (Ipv4Addr::new(190, 93, 240, 0), 20),
        (Ipv4Addr::new(197, 234, 240, 0), 22),
        (Ipv4Addr::new(198, 41, 128, 0), 17),
    ];
    CIDRS.iter().any(|(net, prefix)| {
        let mask = if *prefix == 0 {
            0
        } else {
            u32::MAX << (32 - *prefix)
        };
        (raw & mask) == (u32::from(*net) & mask)
    })
}

fn is_trusted_v6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() {
        return true;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_trusted_v4(v4);
    }
    let raw = u128::from(ip);
    const CIDRS: &[(Ipv6Addr, u8)] = &[
        // ULA private
        (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
        // Official Cloudflare IPv6 proxy ranges (ADR-031)
        (Ipv6Addr::new(0x2400, 0xcb00, 0, 0, 0, 0, 0, 0), 32),
        (Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 0), 32),
        (Ipv6Addr::new(0x2803, 0xf800, 0, 0, 0, 0, 0, 0), 32),
        (Ipv6Addr::new(0x2405, 0xb500, 0, 0, 0, 0, 0, 0), 32),
        (Ipv6Addr::new(0x2405, 0x8100, 0, 0, 0, 0, 0, 0), 32),
        (Ipv6Addr::new(0x2a06, 0x98c0, 0, 0, 0, 0, 0, 0), 29),
        (Ipv6Addr::new(0x2c0f, 0xf248, 0, 0, 0, 0, 0, 0), 32),
    ];
    CIDRS.iter().any(|(net, prefix)| {
        let mask = if *prefix == 0 {
            0
        } else {
            u128::MAX << (128 - *prefix)
        };
        (raw & mask) == (u128::from(*net) & mask)
    })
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

    #[test]
    fn extract_client_ip_rejects_spoofed_headers_from_untrusted_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("1.2.3.4"));
        headers.insert("x-forwarded-for", HeaderValue::from_static("5.6.7.8"));
        let untrusted = "198.51.100.25".parse::<IpAddr>().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(untrusted), false),
            "198.51.100.25"
        );
    }

    #[test]
    fn extract_client_ip_trusts_rightmost_untrusted_hop_from_trusted_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("9.9.9.9, 203.0.113.42, 172.18.0.5"),
        );
        let caddy_peer = "172.18.0.2".parse::<IpAddr>().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(caddy_peer), false),
            "203.0.113.42"
        );
    }

    #[test]
    fn extract_client_ip_fails_closed_without_peer_in_production() {
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.99"));
        assert_eq!(extract_client_ip(&headers, None, false), "direct");
        assert_eq!(extract_client_ip(&headers, None, true), "203.0.113.99");
    }
}
