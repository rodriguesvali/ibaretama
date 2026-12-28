use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_sessions::{
    Expiry, Session, SessionManagerLayer,
    cookie::{SameSite, time::Duration as CookieDuration},
};
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;

use crate::identity::application::ports::IdentityRepository;
use crate::identity::domain::{IdentityError, Role, User, UserId};

pub const SESSION_COOKIE_NAME: &str = "ibaretama_sid";
const AUTH_SESSION_KEY: &str = "auth_session";

// TEC-24 / ADR-023 normative limits
pub const CUSTOMER_INACTIVITY_SECS: i64 = 7 * 24 * 60 * 60;
pub const CUSTOMER_ABSOLUTE_SECS: i64 = 30 * 24 * 60 * 60;
pub const STAFF_INACTIVITY_SECS: i64 = 30 * 60;
pub const STAFF_ABSOLUTE_SECS: i64 = 12 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    pub customer_inactivity_secs: i64,
    pub customer_absolute_secs: i64,
    pub staff_inactivity_secs: i64,
    pub staff_absolute_secs: i64,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            customer_inactivity_secs: CUSTOMER_INACTIVITY_SECS,
            customer_absolute_secs: CUSTOMER_ABSOLUTE_SECS,
            staff_inactivity_secs: STAFF_INACTIVITY_SECS,
            staff_absolute_secs: STAFF_ABSOLUTE_SECS,
        }
    }
}

impl SessionPolicy {
    pub fn limits_for(self, role: Role) -> (i64, i64) {
        if role.is_staff() {
            (self.staff_inactivity_secs, self.staff_absolute_secs)
        } else {
            (self.customer_inactivity_secs, self.customer_absolute_secs)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSession {
    pub user_id: Uuid,
    pub session_version: i64,
    pub created_at_unix: i64,
    pub last_seen_at_unix: i64,
    pub csrf_token: String,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedSession {
    pub user: User,
    pub csrf_token: String,
}

pub fn build_session_layer(
    store: PostgresStore,
    cookie_secure: bool,
) -> SessionManagerLayer<PostgresStore> {
    SessionManagerLayer::new(store)
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(cookie_secure)
        .with_expiry(Expiry::OnInactivity(CookieDuration::seconds(
            CUSTOMER_INACTIVITY_SECS,
        )))
}

pub fn generate_csrf_token() -> String {
    // Two v4 UUIDs provide 244 bits of OS CSPRNG entropy as URL-safe hex without extra deps.
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub async fn establish_session(
    session: &Session,
    user: &User,
    now: DateTime<Utc>,
) -> Result<String, IdentityError> {
    let csrf_token = generate_csrf_token();
    let now_unix = now.timestamp();
    let stored = StoredSession {
        user_id: user.id.into_inner(),
        session_version: user.session_version,
        created_at_unix: now_unix,
        last_seen_at_unix: now_unix,
        csrf_token: csrf_token.clone(),
    };

    let inactivity_secs = if user.role.is_staff() {
        STAFF_INACTIVITY_SECS
    } else {
        CUSTOMER_INACTIVITY_SECS
    };
    session.set_expiry(Some(Expiry::OnInactivity(CookieDuration::seconds(
        inactivity_secs,
    ))));

    session
        .insert(AUTH_SESSION_KEY, stored)
        .await
        .map_err(|e| IdentityError::Internal(format!("failed to persist session: {e}")))?;

    // Rotate session ID after login to prevent session fixation (ADR-007 / ADR-023).
    session
        .cycle_id()
        .await
        .map_err(|e| IdentityError::Internal(format!("failed to rotate session id: {e}")))?;

    Ok(csrf_token)
}

pub async fn validate_and_touch_session<R: IdentityRepository>(
    session: &Session,
    repo: &R,
    policy: SessionPolicy,
    now: DateTime<Utc>,
) -> Result<AuthenticatedSession, IdentityError> {
    let Some(mut stored) = session
        .get::<StoredSession>(AUTH_SESSION_KEY)
        .await
        .map_err(|e| IdentityError::Internal(format!("failed to read session: {e}")))?
    else {
        return Err(IdentityError::InvalidCredentials(
            "authentication required".into(),
        ));
    };

    let Some(user) = repo.find_user_by_id(UserId(stored.user_id)).await? else {
        let _ = session.flush().await;
        return Err(IdentityError::InvalidCredentials(
            "session user no longer exists".into(),
        ));
    };

    // Instant revocation on account deactivation or privilege change (ADR-006 / LOG-07).
    if !user.is_active || user.session_version != stored.session_version {
        let _ = session.flush().await;
        return Err(IdentityError::InvalidCredentials(
            "session has been revoked".into(),
        ));
    }

    let now_unix = now.timestamp();
    let (inactivity_limit, absolute_limit) = policy.limits_for(user.role);

    let idle_secs = now_unix.saturating_sub(stored.last_seen_at_unix);
    let age_secs = now_unix.saturating_sub(stored.created_at_unix);

    if idle_secs > inactivity_limit || age_secs > absolute_limit {
        let _ = session.flush().await;
        return Err(IdentityError::InvalidCredentials("session expired".into()));
    }

    // Throttle session activity writes (60s staff / 300s customer) to avoid DB UPDATE
    // lock contention and WAL write amplification on parallel read-only GET requests.
    let touch_interval_secs = match user.role {
        Role::Admin | Role::Manager => 60,
        Role::Customer => 300,
    };
    if idle_secs >= touch_interval_secs {
        session.set_expiry(Some(Expiry::OnInactivity(CookieDuration::seconds(
            inactivity_limit,
        ))));
        stored.last_seen_at_unix = now_unix;
        session
            .insert(AUTH_SESSION_KEY, &stored)
            .await
            .map_err(|e| {
                IdentityError::Internal(format!("failed to update session activity: {e}"))
            })?;
    }

    Ok(AuthenticatedSession {
        user,
        csrf_token: stored.csrf_token,
    })
}

pub async fn revoke_session(session: &Session) -> Result<(), IdentityError> {
    session
        .flush()
        .await
        .map_err(|e| IdentityError::Internal(format!("failed to flush session: {e}")))
}
