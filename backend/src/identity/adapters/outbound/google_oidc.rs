use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openidconnect::{
    ClaimsVerificationError, ClientId, IssuerUrl, JsonWebKeySetUrl, Nonce,
    SignatureVerificationError,
    core::{CoreIdToken, CoreIdTokenClaims, CoreIdTokenVerifier, CoreJsonWebKeySet},
    reqwest,
};
use tokio::sync::{Mutex, RwLock};

use crate::identity::application::ports::IdentityTokenVerifier;
use crate::identity::domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims};

pub const GOOGLE_ISSUER_URL: &str = "https://accounts.google.com";
pub const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const JWKS_CACHE_TTL: Duration = Duration::from_secs(3600);
const JWKS_REFRESH_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct CachedJwks {
    jwks: CoreJsonWebKeySet,
    fetched_at: Instant,
    last_forced_refresh_at: Option<Instant>,
}

#[derive(Clone)]
pub struct GoogleIdTokenVerifier {
    client_id: ClientId,
    issuer_url: IssuerUrl,
    jwks_url: JsonWebKeySetUrl,
    http_client: reqwest::Client,
    cache: Arc<RwLock<Option<CachedJwks>>>,
    refresh_lock: Arc<Mutex<()>>,
}

impl GoogleIdTokenVerifier {
    pub fn for_google(client_id: impl Into<String>) -> Result<Self, IdentityError> {
        Self::new(client_id, GOOGLE_ISSUER_URL, GOOGLE_JWKS_URL)
    }

    pub fn new(
        client_id: impl Into<String>,
        issuer_url: impl Into<String>,
        jwks_url: impl Into<String>,
    ) -> Result<Self, IdentityError> {
        let client_id_str = client_id.into();
        if client_id_str.trim().is_empty() {
            return Err(IdentityError::InvalidInput(
                "google client_id cannot be empty".into(),
            ));
        }

        let issuer_url = IssuerUrl::new(issuer_url.into())
            .map_err(|e| IdentityError::InvalidInput(format!("invalid issuer_url: {e}")))?;
        let jwks_url = JsonWebKeySetUrl::new(jwks_url.into())
            .map_err(|e| IdentityError::InvalidInput(format!("invalid jwks_url: {e}")))?;

        let http_client = reqwest::ClientBuilder::new()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| IdentityError::Internal(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            client_id: ClientId::new(client_id_str),
            issuer_url,
            jwks_url,
            http_client,
            cache: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        })
    }

    async fn get_jwks(&self, force_refresh: bool) -> Result<CoreJsonWebKeySet, IdentityError> {
        {
            let guard = self.cache.read().await;
            if let Some(cached) = guard.as_ref() {
                if !force_refresh && cached.fetched_at.elapsed() < JWKS_CACHE_TTL {
                    return Ok(cached.jwks.clone());
                }
                if force_refresh
                    && cached
                        .last_forced_refresh_at
                        .is_some_and(|t| t.elapsed() < JWKS_REFRESH_COOLDOWN)
                {
                    return Ok(cached.jwks.clone());
                }
            }
        }

        // Singleflight + cooldown prevents forged `kid` JWTs from amplifying requests to Google JWKS
        // while still allowing the first unknown `kid` after a real key rotation to refresh immediately.
        let _refresh_guard = self.refresh_lock.lock().await;
        {
            let guard = self.cache.read().await;
            if let Some(cached) = guard.as_ref() {
                if !force_refresh && cached.fetched_at.elapsed() < JWKS_CACHE_TTL {
                    return Ok(cached.jwks.clone());
                }
                if force_refresh
                    && cached
                        .last_forced_refresh_at
                        .is_some_and(|t| t.elapsed() < JWKS_REFRESH_COOLDOWN)
                {
                    return Ok(cached.jwks.clone());
                }
            }
        }

        let jwks = CoreJsonWebKeySet::fetch_async(&self.jwks_url, &self.http_client)
            .await
            .map_err(|e| IdentityError::Internal(format!("failed to fetch JWKS: {e}")))?;

        let now = Instant::now();
        let mut guard = self.cache.write().await;
        let last_forced_refresh_at = if force_refresh {
            Some(now)
        } else {
            guard.as_ref().and_then(|c| c.last_forced_refresh_at)
        };
        *guard = Some(CachedJwks {
            jwks: jwks.clone(),
            fetched_at: now,
            last_forced_refresh_at,
        });

        Ok(jwks)
    }

    fn verify_with_jwks<'a>(
        &self,
        id_token: &'a CoreIdToken,
        jwks: CoreJsonWebKeySet,
        expected_nonce: Option<&str>,
    ) -> Result<&'a CoreIdTokenClaims, ClaimsVerificationError> {
        let verifier = CoreIdTokenVerifier::new_public_client(
            self.client_id.clone(),
            self.issuer_url.clone(),
            jwks,
        );

        match expected_nonce {
            Some(expected) => {
                let nonce = Nonce::new(expected.to_string());
                id_token.claims(&verifier, &nonce)
            }
            None => id_token.claims(&verifier, |token_nonce: Option<&Nonce>| match token_nonce {
                None => Ok(()),
                Some(_) => Err("unexpected nonce claim in ID token".to_string()),
            }),
        }
    }
}

impl IdentityTokenVerifier for GoogleIdTokenVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        let id_token = CoreIdToken::from_str(raw_token)
            .map_err(|_| IdentityError::InvalidCredentials("malformed ID token".into()))?;

        let jwks = self.get_jwks(false).await?;

        let claims = match self.verify_with_jwks(&id_token, jwks, expected_nonce) {
            Ok(claims) => claims,
            Err(ClaimsVerificationError::SignatureVerification(
                SignatureVerificationError::NoMatchingKey,
            )) => {
                let refreshed = self.get_jwks(true).await?;
                self.verify_with_jwks(&id_token, refreshed, expected_nonce)
                    .map_err(|_| {
                        IdentityError::InvalidCredentials("ID token verification failed".into())
                    })?
            }
            Err(_) => {
                return Err(IdentityError::InvalidCredentials(
                    "ID token verification failed".into(),
                ));
            }
        };

        let identity = ExternalIdentity::new(claims.issuer().as_str(), claims.subject().as_str())?;
        let email = claims.email().map(|e| e.as_str().to_string());
        let email_verified = claims.email_verified().unwrap_or(false);
        let full_name = claims
            .name()
            .and_then(|localized| localized.get(None))
            .map(|name| name.as_str().to_string())
            .unwrap_or_default();

        Ok(VerifiedGoogleClaims {
            identity,
            email,
            email_verified,
            full_name,
        })
    }
}
