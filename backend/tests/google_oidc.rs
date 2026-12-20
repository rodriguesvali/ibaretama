use std::process::Command;

use chrono::{Duration, Utc};
use ibaretama::identity::{
    adapters::outbound::google_oidc::GoogleIdTokenVerifier,
    application::ports::IdentityTokenVerifier, domain::IdentityError,
};
use openidconnect::{
    Audience, EmptyAdditionalClaims, EndUserEmail, EndUserName, IssuerUrl, JsonWebKeyId,
    LocalizedClaim, Nonce, PrivateSigningKey, StandardClaims, SubjectIdentifier,
    core::{
        CoreIdToken, CoreIdTokenClaims, CoreJsonWebKeySet, CoreJwsSigningAlgorithm,
        CoreRsaPrivateSigningKey,
    },
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn generate_ephemeral_rsa_key(kid: &str) -> CoreRsaPrivateSigningKey {
    let output = Command::new("openssl")
        .args(["genrsa", "-traditional", "2048"])
        .output()
        .expect("openssl should generate ephemeral RSA key");
    assert!(
        output.status.success(),
        "openssl genpkey failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pem = String::from_utf8(output.stdout).expect("PEM must be UTF-8");
    CoreRsaPrivateSigningKey::from_pem(&pem, Some(JsonWebKeyId::new(kid.to_string())))
        .expect("valid RSA signing key")
}

fn sign_token(
    key: &CoreRsaPrivateSigningKey,
    issuer: &str,
    audience: &str,
    subject: &str,
    expires_in_secs: i64,
    nonce: Option<&str>,
) -> String {
    let mut name_claim = LocalizedClaim::new();
    name_claim.insert(None, EndUserName::new("Cida do Vale".to_string()));

    let std_claims = StandardClaims::new(SubjectIdentifier::new(subject.to_string()))
        .set_email(Some(EndUserEmail::new("cida@example.com".to_string())))
        .set_email_verified(Some(true))
        .set_name(Some(name_claim));

    let mut claims = CoreIdTokenClaims::new(
        IssuerUrl::new(issuer.to_string()).expect("valid issuer"),
        vec![Audience::new(audience.to_string())],
        Utc::now() + Duration::seconds(expires_in_secs),
        Utc::now(),
        std_claims,
        EmptyAdditionalClaims {},
    );

    if let Some(n) = nonce {
        claims = claims.set_nonce(Some(Nonce::new(n.to_string())));
    }

    CoreIdToken::new(
        claims,
        key,
        CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
        None,
        None,
    )
    .expect("token signing should succeed")
    .to_string()
}

#[tokio::test]
async fn verifies_valid_rs256_token_and_rejects_invalid_claims() {
    let mock_server = MockServer::start().await;
    let key = generate_ephemeral_rsa_key("kid-1");
    let jwks = CoreJsonWebKeySet::new(vec![key.as_verification_key()]);

    Mock::given(method("GET"))
        .and(path("/certs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&jwks))
        .mount(&mock_server)
        .await;

    let issuer = "https://accounts.google.com";
    let client_id = "ibaretama-test-client.apps.googleusercontent.com";
    let verifier =
        GoogleIdTokenVerifier::new(client_id, issuer, format!("{}/certs", mock_server.uri()))
            .expect("verifier should construct");

    // 1. Valid token with matching nonce succeeds
    let valid_jwt = sign_token(
        &key,
        issuer,
        client_id,
        "google-sub-42",
        300,
        Some("nonce-abc"),
    );
    let verified = verifier
        .verify_id_token(&valid_jwt, Some("nonce-abc"))
        .await
        .expect("valid token must pass verification");

    assert_eq!(verified.identity.issuer(), issuer);
    assert_eq!(verified.identity.subject(), "google-sub-42");
    assert_eq!(verified.email.as_deref(), Some("cida@example.com"));
    assert!(verified.email_verified);
    assert_eq!(verified.full_name, "Cida do Vale");

    // 2. Wrong nonce rejected
    let bad_nonce = verifier
        .verify_id_token(&valid_jwt, Some("wrong-nonce"))
        .await;
    assert!(matches!(
        bad_nonce,
        Err(IdentityError::InvalidCredentials(_))
    ));

    // 3. Wrong audience rejected
    let wrong_aud = sign_token(&key, issuer, "other-client-id", "google-sub-42", 300, None);
    assert!(matches!(
        verifier.verify_id_token(&wrong_aud, None).await,
        Err(IdentityError::InvalidCredentials(_))
    ));

    // 4. Wrong issuer rejected
    let wrong_iss = sign_token(
        &key,
        "https://evil.example.com",
        client_id,
        "google-sub-42",
        300,
        None,
    );
    assert!(matches!(
        verifier.verify_id_token(&wrong_iss, None).await,
        Err(IdentityError::InvalidCredentials(_))
    ));

    // 5. Expired token rejected
    let expired = sign_token(&key, issuer, client_id, "google-sub-42", -120, None);
    assert!(matches!(
        verifier.verify_id_token(&expired, None).await,
        Err(IdentityError::InvalidCredentials(_))
    ));

    // 6. Signature from unknown key rejected
    let rogue_key = generate_ephemeral_rsa_key("kid-1");
    let forged = sign_token(&rogue_key, issuer, client_id, "google-sub-42", 300, None);
    assert!(matches!(
        verifier.verify_id_token(&forged, None).await,
        Err(IdentityError::InvalidCredentials(_))
    ));
}

#[tokio::test]
async fn refreshes_jwks_automatically_on_key_rotation() {
    let mock_server = MockServer::start().await;
    let key_v1 = generate_ephemeral_rsa_key("kid-v1");
    let key_v2 = generate_ephemeral_rsa_key("kid-v2");

    let jwks_v1 = CoreJsonWebKeySet::new(vec![key_v1.as_verification_key()]);
    let jwks_v2 = CoreJsonWebKeySet::new(vec![key_v2.as_verification_key()]);

    Mock::given(method("GET"))
        .and(path("/certs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&jwks_v1))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/certs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&jwks_v2))
        .mount(&mock_server)
        .await;

    let issuer = "https://accounts.google.com";
    let client_id = "ibaretama-rotation-client";
    let verifier =
        GoogleIdTokenVerifier::new(client_id, issuer, format!("{}/certs", mock_server.uri()))
            .expect("verifier should construct");

    // Warm JWKS cache with key_v1
    let jwt_v1 = sign_token(&key_v1, issuer, client_id, "sub-1", 300, None);
    verifier
        .verify_id_token(&jwt_v1, None)
        .await
        .expect("initial v1 token must pass");

    // Rotate to key_v2: verifier must detect NoMatchingKey, refetch JWKS, and validate
    let jwt_v2 = sign_token(&key_v2, issuer, client_id, "sub-2", 300, None);
    let verified = verifier
        .verify_id_token(&jwt_v2, None)
        .await
        .expect("rotated v2 token must pass after JWKS refresh");

    assert_eq!(verified.identity.subject(), "sub-2");
}
