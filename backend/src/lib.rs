pub mod bootstrap;
pub mod catalog;
pub mod checkout;
pub mod identity;
pub mod inventory;
pub mod orders;
pub mod shared;
pub mod shipping;

pub use bootstrap::{AppState, build_router, config};
