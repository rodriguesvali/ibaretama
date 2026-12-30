use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use thiserror::Error;

use crate::shipping::domain::eligibility::ShippingPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEnv {
    Development,
    Test,
    Production,
}

impl AppEnv {
    pub fn parse(raw: &str) -> Result<Self, ConfigError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "development" => Ok(Self::Development),
            "test" => Ok(Self::Test),
            "production" => Ok(Self::Production),
            other => Err(ConfigError::InvalidVar {
                var: "APP_ENV",
                reason: format!("expected one of development, test, production; got '{other}'"),
            }),
        }
    }

    pub fn is_development(self) -> bool {
        matches!(self, Self::Development)
    }
}

impl fmt::Display for AppEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Development => f.write_str("development"),
            Self::Test => f.write_str("test"),
            Self::Production => f.write_str("production"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MelhorEnvioConfig {
    pub base_url: String,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub redirect_uri: Option<String>,
    /// Optional direct static Bearer token (mainly for tests or manual override when OAuth isn't used).
    pub static_api_token: Option<String>,
    pub user_agent: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShippingConfig {
    pub origin_postal_code: String,
    pub origin_state: String,
    pub melhor_envio: Option<MelhorEnvioConfig>,
    pub policy: ShippingPolicy,
}

impl Default for ShippingConfig {
    fn default() -> Self {
        Self {
            origin_postal_code: "30140071".to_string(),
            origin_state: "MG".to_string(),
            melhor_envio: None,
            policy: ShippingPolicy::default(),
        }
    }
}

impl ShippingConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let origin_raw = lookup("SHIPPING_ORIGIN_POSTAL_CODE")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "30140071".to_string());

        let origin_postal_code = crate::shipping::domain::normalize_postal_code(&origin_raw)
            .map_err(|err| ConfigError::InvalidVar {
                var: "SHIPPING_ORIGIN_POSTAL_CODE",
                reason: err.to_string(),
            })?;

        let origin_state =
            crate::shipping::domain::infer_brazilian_state_from_postal_code(&origin_postal_code)
                .ok_or_else(|| ConfigError::InvalidVar {
                    var: "SHIPPING_ORIGIN_POSTAL_CODE",
                    reason: "postal code does not map to a known Brazilian state".to_string(),
                })?
                .to_string();

        let client_id = lookup("MELHOR_ENVIO_CLIENT_ID")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let client_secret = lookup("MELHOR_ENVIO_CLIENT_SECRET")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let redirect_uri = lookup("MELHOR_ENVIO_REDIRECT_URI")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let static_api_token = lookup("MELHOR_ENVIO_API_TOKEN")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let any_oauth = client_id.is_some() || client_secret.is_some();
        if any_oauth && (client_id.is_none() || client_secret.is_none()) {
            return Err(ConfigError::InvalidVar {
                var: "MELHOR_ENVIO_CLIENT_ID",
                reason: "both MELHOR_ENVIO_CLIENT_ID and MELHOR_ENVIO_CLIENT_SECRET must be set together"
                    .to_string(),
            });
        }

        let melhor_envio = if any_oauth || static_api_token.is_some() {
            let base_url = lookup("MELHOR_ENVIO_BASE_URL")
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "https://sandbox.melhorenvio.com.br".to_string());
            let user_agent = lookup("MELHOR_ENVIO_USER_AGENT")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "Ibaretama (contato@ibaretama.example)".to_string());
            let resolved_redirect = redirect_uri.or_else(|| {
                any_oauth.then(|| {
                    "http://localhost:8080/api/v1/admin/shipping/melhor-envio/callback".to_string()
                })
            });
            Some(MelhorEnvioConfig {
                base_url,
                client_id,
                client_secret,
                redirect_uri: resolved_redirect,
                static_api_token,
                user_agent,
            })
        } else {
            None
        };

        let allowed_service_codes = parse_csv_list(lookup("SHIPPING_ALLOWED_SERVICES"));
        let blocked_service_codes = parse_csv_list(lookup("SHIPPING_BLOCKED_SERVICES"));
        let max_transit_days = match lookup("SHIPPING_MAX_TRANSIT_DAYS") {
            Some(raw) if !raw.trim().is_empty() => {
                let days = raw
                    .trim()
                    .parse::<i32>()
                    .map_err(|err| ConfigError::InvalidVar {
                        var: "SHIPPING_MAX_TRANSIT_DAYS",
                        reason: format!("expected positive integer days: {err}"),
                    })?;
                if days <= 0 {
                    return Err(ConfigError::InvalidVar {
                        var: "SHIPPING_MAX_TRANSIT_DAYS",
                        reason: "must be greater than zero".to_string(),
                    });
                }
                Some(days)
            }
            _ => None,
        };

        Ok(Self {
            origin_postal_code,
            origin_state,
            melhor_envio,
            policy: ShippingPolicy {
                allowed_service_codes,
                blocked_service_codes,
                max_transit_days,
            },
        })
    }
}

fn parse_csv_list(raw: Option<String>) -> Vec<String> {
    raw.map(|value| {
        value
            .split(',')
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

/// Mercado Pago Checkout Pro configuration (ADR-003 / COM-06..08).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MercadoPagoConfig {
    pub base_url: String,
    pub access_token: Option<String>,
    pub webhook_secret: Option<String>,
    pub collector_id: Option<String>,
    pub mode: crate::payments::domain::MercadoPagoMode,
    pub use_sandbox_init_point: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentConfig {
    pub mercado_pago: MercadoPagoConfig,
}

impl Default for PaymentConfig {
    fn default() -> Self {
        Self {
            mercado_pago: MercadoPagoConfig {
                base_url:
                    crate::payments::adapters::outbound::mercadopago::DEFAULT_MERCADO_PAGO_BASE_URL
                        .to_string(),
                access_token: None,
                webhook_secret: None,
                collector_id: None,
                mode: crate::payments::domain::MercadoPagoMode::Orders,
                use_sandbox_init_point: true,
            },
        }
    }
}

impl PaymentConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let base_url = lookup("MERCADOPAGO_BASE_URL")
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                crate::payments::adapters::outbound::mercadopago::DEFAULT_MERCADO_PAGO_BASE_URL
                    .to_string()
            });

        let mode = match lookup("MERCADOPAGO_MODE") {
            Some(raw) if !raw.trim().is_empty() => {
                crate::payments::domain::MercadoPagoMode::parse(&raw).map_err(|err| {
                    ConfigError::InvalidVar {
                        var: "MERCADOPAGO_MODE",
                        reason: err.to_string(),
                    }
                })?
            }
            _ => crate::payments::domain::MercadoPagoMode::Orders,
        };

        let access_token = lookup("MERCADOPAGO_ACCESS_TOKEN")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let webhook_secret = lookup("MERCADOPAGO_WEBHOOK_SECRET")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let collector_id = lookup("MERCADOPAGO_COLLECTOR_ID")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let use_sandbox_init_point = match lookup("MERCADOPAGO_USE_SANDBOX_INIT_POINT") {
            Some(raw) if !raw.trim().is_empty() => {
                parse_bool(&raw, "MERCADOPAGO_USE_SANDBOX_INIT_POINT")?
            }
            _ => true,
        };

        Ok(Self {
            mercado_pago: MercadoPagoConfig {
                base_url,
                access_token,
                webhook_secret,
                collector_id,
                mode,
                use_sandbox_init_point,
            },
        })
    }

    /// ADR-025 / COM-06: Fail fast at startup when running in production without
    /// mandatory Mercado Pago credentials, webhook secret, collector_id, or with sandbox enabled.
    pub fn validate_for_env(&self, app_env: AppEnv) -> Result<(), ConfigError> {
        if !matches!(app_env, AppEnv::Production) {
            return Ok(());
        }
        if self.mercado_pago.access_token.is_none() {
            return Err(ConfigError::MissingVar("MERCADOPAGO_ACCESS_TOKEN"));
        }
        if self.mercado_pago.webhook_secret.is_none() {
            return Err(ConfigError::MissingVar("MERCADOPAGO_WEBHOOK_SECRET"));
        }
        if self.mercado_pago.collector_id.is_none() {
            return Err(ConfigError::MissingVar("MERCADOPAGO_COLLECTOR_ID"));
        }
        if self.mercado_pago.use_sandbox_init_point {
            return Err(ConfigError::InvalidVar {
                var: "MERCADOPAGO_USE_SANDBOX_INIT_POINT",
                reason: "must be false in production".to_string(),
            });
        }
        Ok(())
    }
}

/// ADR-015 / LOG-08: Optional Gmail/SMTP configuration for selective transactional emails (Lettre).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SmtpConfig {
    pub host: Option<String>,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from_address: Option<String>,
}

impl SmtpConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let host = lookup("SMTP_HOST")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let port = match lookup("SMTP_PORT") {
            Some(raw) if !raw.trim().is_empty() => {
                raw.trim()
                    .parse::<u16>()
                    .map_err(|err| ConfigError::InvalidVar {
                        var: "SMTP_PORT",
                        reason: format!("expected valid TCP port: {err}"),
                    })?
            }
            _ => 587,
        };
        let username = lookup("SMTP_USERNAME")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let password = lookup("SMTP_PASSWORD")
            .map(|v| v.to_string())
            .filter(|v| !v.is_empty());
        let from_address = lookup("SMTP_FROM")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        Ok(Self {
            host,
            port,
            username,
            password,
            from_address,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.host.is_some()
            && self.username.is_some()
            && self.password.is_some()
            && self.from_address.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub app_env: AppEnv,
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub cookie_secure: bool,
    pub google_client_id: Option<String>,
    pub allowed_origins: Vec<String>,
    pub image_storage_path: PathBuf,
    pub public_base_url: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("missing required environment variable: {0}")]
    MissingVar(&'static str),
    #[error("invalid value for {var}: {reason}")]
    InvalidVar { var: &'static str, reason: String },
}

impl AppConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let app_env_raw = require_non_empty(&lookup, "APP_ENV")?;
        let app_env = AppEnv::parse(&app_env_raw)?;
        let host_raw = require_non_empty(&lookup, "APP_HOST")?;
        let port_raw = require_non_empty(&lookup, "APP_PORT")?;
        let database_url = require_non_empty(&lookup, "DATABASE_URL")?;

        let host: IpAddr = host_raw.parse().map_err(|err| ConfigError::InvalidVar {
            var: "APP_HOST",
            reason: format!("expected valid IP address: {err}"),
        })?;

        let port: u16 = port_raw.parse().map_err(|err| ConfigError::InvalidVar {
            var: "APP_PORT",
            reason: format!("expected valid TCP port: {err}"),
        })?;

        let cookie_secure = match lookup("COOKIE_SECURE") {
            Some(raw) if !raw.trim().is_empty() => parse_bool(&raw, "COOKIE_SECURE")?,
            _ => !app_env.is_development(),
        };

        if matches!(app_env, AppEnv::Production) && !cookie_secure {
            return Err(ConfigError::InvalidVar {
                var: "COOKIE_SECURE",
                reason: "must be true in production".to_string(),
            });
        }

        let google_client_id = lookup("GOOGLE_CLIENT_ID")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        if matches!(app_env, AppEnv::Production) && google_client_id.is_none() {
            return Err(ConfigError::MissingVar("GOOGLE_CLIENT_ID"));
        }

        let allowed_origins = match lookup("ALLOWED_ORIGINS") {
            Some(raw) if !raw.trim().is_empty() => raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            _ if matches!(app_env, AppEnv::Production) => {
                return Err(ConfigError::MissingVar("ALLOWED_ORIGINS"));
            }
            _ => vec![
                "http://localhost:4200".to_string(),
                "http://127.0.0.1:4200".to_string(),
            ],
        };

        let image_storage_path = match lookup("IMAGE_STORAGE_PATH") {
            Some(raw) if !raw.trim().is_empty() => PathBuf::from(raw.trim()),
            _ if matches!(app_env, AppEnv::Production) => {
                return Err(ConfigError::MissingVar("IMAGE_STORAGE_PATH"));
            }
            _ => PathBuf::from("./storage/images"),
        };

        let public_base_url = match lookup("PUBLIC_BASE_URL") {
            Some(raw) if !raw.trim().is_empty() => raw.trim().trim_end_matches('/').to_string(),
            _ if matches!(app_env, AppEnv::Production) => {
                return Err(ConfigError::MissingVar("PUBLIC_BASE_URL"));
            }
            _ => "http://localhost:4200".to_string(),
        };

        Ok(Self {
            app_env,
            bind_addr: SocketAddr::new(host, port),
            database_url,
            cookie_secure,
            google_client_id,
            allowed_origins,
            image_storage_path,
            public_base_url,
        })
    }

    pub fn swagger_enabled(&self) -> bool {
        self.app_env.is_development()
    }
}

fn require_non_empty<F>(lookup: &F, var: &'static str) -> Result<String, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    match lookup(var) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ConfigError::MissingVar(var)),
    }
}

fn parse_bool(raw: &str, var: &'static str) -> Result<bool, ConfigError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        other => Err(ConfigError::InvalidVar {
            var,
            reason: format!("expected boolean true/false; got '{other}'"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{AppConfig, AppEnv, ConfigError, PaymentConfig, ShippingConfig};

    fn valid_vars() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("APP_ENV", "development"),
            ("APP_HOST", "0.0.0.0"),
            ("APP_PORT", "8080"),
            ("DATABASE_URL", "postgres://user:pass@localhost:5432/db"),
        ])
    }

    #[test]
    fn parses_valid_development_configuration() {
        let vars = valid_vars();
        let cfg = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect("valid config should parse");

        assert_eq!(cfg.app_env, AppEnv::Development);
        assert_eq!(cfg.bind_addr.to_string(), "0.0.0.0:8080");
        assert_eq!(cfg.database_url, "postgres://user:pass@localhost:5432/db");
        assert!(!cfg.cookie_secure);
        assert!(cfg.swagger_enabled());
        assert_eq!(
            cfg.allowed_origins,
            vec!["http://localhost:4200", "http://127.0.0.1:4200"]
        );
    }

    #[test]
    fn production_disables_swagger_and_requires_secure_settings() {
        let mut vars = valid_vars();
        vars.insert("APP_ENV", "production");
        vars.insert(
            "GOOGLE_CLIENT_ID",
            "prod-client-id.apps.googleusercontent.com",
        );
        vars.insert("ALLOWED_ORIGINS", "https://ibaretama.example");
        vars.insert("IMAGE_STORAGE_PATH", "/var/lib/ibaretama/images");
        vars.insert("PUBLIC_BASE_URL", "https://ibaretama.example/");

        let cfg = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect("production config with required vars should parse");
        assert_eq!(cfg.app_env, AppEnv::Production);
        assert!(cfg.cookie_secure);
        assert!(!cfg.swagger_enabled());
        assert_eq!(cfg.allowed_origins, vec!["https://ibaretama.example"]);
        assert_eq!(
            cfg.image_storage_path.to_str(),
            Some("/var/lib/ibaretama/images")
        );
        assert_eq!(cfg.public_base_url, "https://ibaretama.example");

        vars.insert("COOKIE_SECURE", "false");
        let err = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect_err("insecure cookie in production must fail");
        assert!(matches!(
            err,
            ConfigError::InvalidVar {
                var: "COOKIE_SECURE",
                ..
            }
        ));
    }

    #[test]
    fn production_rejects_missing_google_client_id() {
        let mut vars = valid_vars();
        vars.insert("APP_ENV", "production");
        vars.insert("ALLOWED_ORIGINS", "https://ibaretama.example");

        let err = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect_err("production without GOOGLE_CLIENT_ID must fail");
        assert_eq!(err, ConfigError::MissingVar("GOOGLE_CLIENT_ID"));
    }

    #[test]
    fn rejects_missing_database_url() {
        let mut vars = valid_vars();
        vars.remove("DATABASE_URL");

        let err = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect_err("missing DATABASE_URL must fail");

        assert_eq!(err, ConfigError::MissingVar("DATABASE_URL"));
    }

    #[test]
    fn rejects_invalid_port() {
        let mut vars = valid_vars();
        vars.insert("APP_PORT", "not-a-port");

        let err = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect_err("invalid port must fail");

        assert!(matches!(
            err,
            ConfigError::InvalidVar {
                var: "APP_PORT",
                ..
            }
        ));
    }

    #[test]
    fn production_payment_config_requires_credentials_collector_and_disables_sandbox() {
        let empty = PaymentConfig::default();
        assert!(empty.validate_for_env(AppEnv::Development).is_ok());
        assert_eq!(
            empty.validate_for_env(AppEnv::Production),
            Err(ConfigError::MissingVar("MERCADOPAGO_ACCESS_TOKEN"))
        );

        let mut vars = HashMap::from([
            ("MERCADOPAGO_ACCESS_TOKEN", "prod-token"),
            ("MERCADOPAGO_WEBHOOK_SECRET", "prod-secret"),
            ("MERCADOPAGO_COLLECTOR_ID", "3972722994"),
            ("MERCADOPAGO_USE_SANDBOX_INIT_POINT", "true"),
        ]);
        let cfg_sandbox =
            PaymentConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string())).unwrap();
        assert!(matches!(
            cfg_sandbox.validate_for_env(AppEnv::Production),
            Err(ConfigError::InvalidVar {
                var: "MERCADOPAGO_USE_SANDBOX_INIT_POINT",
                ..
            })
        ));

        vars.insert("MERCADOPAGO_USE_SANDBOX_INIT_POINT", "false");
        let cfg_ok = PaymentConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string())).unwrap();
        assert!(cfg_ok.validate_for_env(AppEnv::Production).is_ok());
    }

    #[test]
    fn shipping_config_parses_optional_guardrails_and_rejects_invalid_max_transit_days() {
        let empty = ShippingConfig::from_lookup(|_| None).unwrap();
        assert!(empty.policy.allowed_service_codes.is_empty());
        assert!(empty.policy.blocked_service_codes.is_empty());
        assert_eq!(empty.policy.max_transit_days, None);

        let vars = HashMap::from([
            ("SHIPPING_ALLOWED_SERVICES", " 1, 2 , "),
            ("SHIPPING_BLOCKED_SERVICES", "31,17"),
            ("SHIPPING_MAX_TRANSIT_DAYS", "10"),
        ]);
        let cfg = ShippingConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string())).unwrap();
        assert_eq!(cfg.policy.allowed_service_codes, vec!["1", "2"]);
        assert_eq!(cfg.policy.blocked_service_codes, vec!["31", "17"]);
        assert_eq!(cfg.policy.max_transit_days, Some(10));

        let bad_zero = HashMap::from([("SHIPPING_MAX_TRANSIT_DAYS", "0")]);
        let err = ShippingConfig::from_lookup(|k| bad_zero.get(k).map(|v| (*v).to_string()))
            .expect_err("zero max_transit_days must fail");
        assert!(matches!(
            err,
            ConfigError::InvalidVar {
                var: "SHIPPING_MAX_TRANSIT_DAYS",
                ..
            }
        ));
    }
}
