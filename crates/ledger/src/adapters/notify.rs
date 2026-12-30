use async_trait::async_trait;
use propty_core::AppError;

use crate::domain::TransactionEvent;
use crate::ports::outbound::NotificationPort;

/// The MVP notification adapter: logs each event to tracing.
pub struct LogNotifications;

#[async_trait]
impl NotificationPort for LogNotifications {
    async fn notify(&self, event: &TransactionEvent) -> Result<(), AppError> {
        tracing::info!(
            transaction = %event.transaction_id.0,
            event = event.event_type.as_str(),
            actor = %event.actor_user_id.0,
            role = event.actor_role.as_str(),
            "ledger notification"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use propty_core::{Role, TransactionEventId, TransactionId, UserId};
    use uuid::Uuid;

    #[tokio::test]
    async fn logging_a_notification_succeeds() {
        let event = TransactionEvent {
            id: TransactionEventId(Uuid::new_v4()),
            transaction_id: TransactionId(Uuid::new_v4()),
            event_type: crate::domain::TransactionEventType::Created,
            actor_user_id: UserId(Uuid::new_v4()),
            actor_role: Role::Client,
            note: None,
            created_at: chrono::Utc::now(),
        };
        LogNotifications.notify(&event).await.expect("logged");
    }
}
