pub mod cart;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CheckoutError {
    #[error("invalid checkout input: {0}")]
    InvalidInput(String),
    #[error("checkout resource not found: {0}")]
    NotFound(String),
    #[error("checkout conflict: {0}")]
    Conflict(String),
    #[error("unauthorized checkout access: {0}")]
    Unauthorized(String),
    #[error("internal checkout error: {0}")]
    Internal(String),
}
