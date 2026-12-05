//! JSON-RPC parameter decoding and result encoding helpers for [`super::ProfilerService`].

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::ProfilerError;

/// Decode request parameters, treating `null` as an empty object.
pub(super) fn params<T: DeserializeOwned>(value: Value) -> Result<T, ProfilerError> {
    let value = if value.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        value
    };
    serde_json::from_value(value).map_err(|err| ProfilerError::InvalidParams(err.to_string()))
}

/// Encode a result.
pub(super) fn encode<T: Serialize>(value: &T) -> Result<Value, ProfilerError> {
    serde_json::to_value(value)
        .map_err(|err| ProfilerError::Other(format!("cannot encode result: {err}")))
}

/// A wire PID as `u32`.
pub(super) fn pid_of(pid: i64) -> Result<u32, ProfilerError> {
    u32::try_from(pid)
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(|| ProfilerError::InvalidParams(format!("invalid pid {pid}")))
}
