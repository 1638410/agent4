//! Shared utilities for agent4.
//!
//! Common helper functions used across modules.

use std::time::{SystemTime, UNIX_EPOCH};

/// Return the current Unix timestamp in seconds as f64.
pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
