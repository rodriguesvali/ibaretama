use std::net::{IpAddr, SocketAddr};

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub app_env: String,
    pub bind_addr: SocketAddr,
    pub database_url: String,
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
        let app_env = require_non_empty(&lookup, "APP_ENV")?;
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

        Ok(Self {
            app_env,
            bind_addr: SocketAddr::new(host, port),
            database_url,
        })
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{AppConfig, ConfigError};

    fn valid_vars() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("APP_ENV", "development"),
            ("APP_HOST", "0.0.0.0"),
            ("APP_PORT", "8080"),
            ("DATABASE_URL", "postgres://user:pass@localhost:5432/db"),
        ])
    }

    #[test]
    fn parses_valid_configuration() {
        let vars = valid_vars();
        let cfg = AppConfig::from_lookup(|k| vars.get(k).map(|v| (*v).to_string()))
            .expect("valid config should parse");

        assert_eq!(cfg.app_env, "development");
        assert_eq!(cfg.bind_addr.to_string(), "0.0.0.0:8080");
        assert_eq!(cfg.database_url, "postgres://user:pass@localhost:5432/db");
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
}
