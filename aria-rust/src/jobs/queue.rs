use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const MAIN_STREAM: &str = "aria:jobs:main";
pub const DLQ_STREAM: &str = "aria:jobs:dlq";
pub const CONSUMER_GROUP: &str = "aria-workers";
pub const MAX_RETRIES: u32 = 3;
pub const DEFAULT_IDEMPOTENCY_TTL_SECS: u64 = 86_400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobPayload {
    SendEmail {
        to: String,
        subject: String,
        body: String,
        idempotency_key: String,
    },
    AccessEventNotify {
        room_id: i32,
        actor_id: Option<String>,
        granted: bool,
        event_key: String,
    },
}

impl JobPayload {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::SendEmail { .. } => "send_email",
            Self::AccessEventNotify { .. } => "access_event_notify",
        }
    }

    pub fn idempotency_key(&self) -> String {
        match self {
            Self::SendEmail {
                idempotency_key, ..
            } => format!("aria:idemp:job:email:{idempotency_key}"),
            Self::AccessEventNotify { event_key, .. } => {
                format!("aria:idemp:job:access:{event_key}")
            }
        }
    }
}

/// Atomically claim an idempotency key in Valkey (`SET key 1 NX EX ttl_secs`).
/// Returns `Ok(true)` if newly claimed, `Ok(false)` if already present.
pub async fn claim_idempotency_key(
    valkey: &redis::Client,
    key: &str,
    ttl_secs: u64,
) -> Result<bool, AppError> {
    let mut conn = valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    let result: Option<String> = redis::cmd("SET")
        .arg(key)
        .arg("1")
        .arg("NX")
        .arg("EX")
        .arg(ttl_secs)
        .query_async(&mut conn)
        .await
        .map_err(|e| AppError::Internal(format!("valkey SET NX error: {e}")))?;

    Ok(result.is_some())
}

/// Ensure the Valkey Stream consumer group exists (idempotent).
pub async fn ensure_consumer_group(valkey: &redis::Client) -> Result<(), AppError> {
    let mut conn = valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    let res: redis::RedisResult<String> = redis::cmd("XGROUP")
        .arg("CREATE")
        .arg(MAIN_STREAM)
        .arg(CONSUMER_GROUP)
        .arg("0")
        .arg("MKSTREAM")
        .query_async(&mut conn)
        .await;

    match res {
        Ok(_) => Ok(()),
        Err(err) if err.to_string().contains("BUSYGROUP") => Ok(()),
        Err(err) => Err(AppError::Internal(format!(
            "valkey XGROUP CREATE error: {err}"
        ))),
    }
}

/// Enqueue a job onto `aria:jobs:main` if its idempotency key has not yet been claimed.
/// Returns `Ok(true)` when enqueued, `Ok(false)` when deduplicated.
pub async fn enqueue_job(valkey: &redis::Client, payload: &JobPayload) -> Result<bool, AppError> {
    let key = payload.idempotency_key();
    let claimed = claim_idempotency_key(valkey, &key, DEFAULT_IDEMPOTENCY_TTL_SECS).await?;
    if !claimed {
        return Ok(false);
    }

    let json = serde_json::to_string(payload)
        .map_err(|e| AppError::Internal(format!("job serialization error: {e}")))?;

    let mut conn = valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    let _: String = redis::cmd("XADD")
        .arg(MAIN_STREAM)
        .arg("*")
        .arg("payload")
        .arg(json)
        .arg("attempts")
        .arg(0u32)
        .query_async(&mut conn)
        .await
        .map_err(|e| AppError::Internal(format!("valkey XADD error: {e}")))?;

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_payload_round_trips_json() {
        let job = JobPayload::SendEmail {
            to: "user@example.com".to_string(),
            subject: "Booking Confirmed".to_string(),
            body: "Room 101 reserved".to_string(),
            idempotency_key: "booking-42".to_string(),
        };
        let encoded = serde_json::to_string(&job).expect("serialize job");
        let decoded: JobPayload = serde_json::from_str(&encoded).expect("deserialize job");
        assert_eq!(job, decoded);
        assert_eq!(job.kind_name(), "send_email");
        assert_eq!(job.idempotency_key(), "aria:idemp:job:email:booking-42");
    }
}
