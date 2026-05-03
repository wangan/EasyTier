//! Integration tests for the admin binding + approval workflow.
//!
//! These run against an in-memory SQLite DB via `Db::memory_db()` + the
//! migrator, exercising the raw SeaORM entities and `pending` module. We
//! deliberately do not spin the full axum router here — the router's
//! correctness is a thin wrapper over these DB interactions.

#[cfg(test)]
mod tests {
    use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
    use sqlx::types::chrono;

    use crate::client_manager::pending::{
        self, HeartbeatGate, HeartbeatSnapshot,
    };
    use crate::db::{Db, entity};

    async fn fresh_db() -> Db {
        Db::memory_db().await
    }

    #[tokio::test]
    async fn first_bind_token_is_seeded_unused() {
        let db = fresh_db().await;
        let tokens = entity::admin_bind_tokens::Entity::find()
            .all(db.orm_db())
            .await
            .unwrap();
        assert_eq!(tokens.len(), 1, "migration must seed a first-admin token");
        let t = &tokens[0];
        assert_eq!(t.used_count, 0);
        assert_eq!(t.max_uses, 1);
        assert!(t.issued_by_user_id.is_none());
        assert!(!t.revoked);
        assert!(!t.token.is_empty());

        // admin_bindings is empty initially.
        let bindings = entity::admin_bindings::Entity::find()
            .all(db.orm_db())
            .await
            .unwrap();
        assert!(bindings.is_empty());
    }

    #[tokio::test]
    async fn heartbeat_unknown_token_lands_in_pending() {
        let db = fresh_db().await;
        let snap = HeartbeatSnapshot {
            machine_id: "machine-A",
            user_token: "tok-xyz",
            hostname: Some("host-A"),
            device_os: Some("linux"),
            easytier_version: Some("2.6.1"),
            client_url: Some("udp://1.2.3.4:51820"),
        };
        let gate = pending::record_unknown_token(db.orm_db(), snap).await.unwrap();
        assert_eq!(gate, HeartbeatGate::Pending);

        let rows = entity::pending_clients::Entity::find()
            .all(db.orm_db())
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "pending");
        assert_eq!(rows[0].user_token, "tok-xyz");
        assert_eq!(rows[0].hostname.as_deref(), Some("host-A"));
    }

    #[tokio::test]
    async fn approved_then_expired_flips_on_heartbeat() {
        let db = fresh_db().await;

        // Insert a pre-approved row that's already past expiry.
        let past = chrono::Utc::now().fixed_offset() - ::chrono::Duration::seconds(60);
        let now = chrono::Utc::now().fixed_offset();
        let am = entity::pending_clients::ActiveModel {
            machine_id: Set("machine-B".into()),
            user_token: Set("tok-B".into()),
            status: Set("approved".into()),
            approved_at: Set(Some(past)),
            expires_at: Set(Some(past)),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        am.insert(db.orm_db()).await.unwrap();

        // User exists so reconcile_known_user takes the approved path.
        let snap = HeartbeatSnapshot {
            machine_id: "machine-B",
            user_token: "tok-B",
            hostname: None,
            device_os: None,
            easytier_version: None,
            client_url: None,
        };
        let gate = pending::reconcile_known_user(db.orm_db(), snap)
            .await
            .unwrap();
        assert_eq!(gate, HeartbeatGate::Expired);

        let row = entity::pending_clients::Entity::find()
            .filter(entity::pending_clients::Column::MachineId.eq("machine-B"))
            .one(db.orm_db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "expired");
    }

    #[tokio::test]
    async fn grandfather_row_is_backfilled_on_first_heartbeat() {
        let db = fresh_db().await;

        // Simulate a row left behind by the migration: approved + empty token.
        let now = chrono::Utc::now().fixed_offset();
        let am = entity::pending_clients::ActiveModel {
            machine_id: Set("machine-C".into()),
            user_token: Set("".into()), // grandfather marker
            status: Set("approved".into()),
            approved_at: Set(Some(now)),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        am.insert(db.orm_db()).await.unwrap();

        let snap = HeartbeatSnapshot {
            machine_id: "machine-C",
            user_token: "tok-C",
            hostname: Some("legacy-host"),
            device_os: None,
            easytier_version: None,
            client_url: None,
        };
        let gate = pending::reconcile_known_user(db.orm_db(), snap)
            .await
            .unwrap();
        assert_eq!(gate, HeartbeatGate::Approved);

        let row = entity::pending_clients::Entity::find()
            .filter(entity::pending_clients::Column::MachineId.eq("machine-C"))
            .one(db.orm_db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.user_token, "tok-C");
        assert_eq!(row.status, "approved");
        assert_eq!(row.hostname.as_deref(), Some("legacy-host"));
    }

    #[tokio::test]
    async fn sweep_expired_flips_offline_rows() {
        let db = fresh_db().await;
        let past = chrono::Utc::now().fixed_offset() - ::chrono::Duration::seconds(3600);
        let now = chrono::Utc::now().fixed_offset();

        let am = entity::pending_clients::ActiveModel {
            machine_id: Set("machine-D".into()),
            user_token: Set("tok-D".into()),
            status: Set("approved".into()),
            approved_at: Set(Some(past)),
            expires_at: Set(Some(past)),
            created_at: Set(past),
            updated_at: Set(past),
            ..Default::default()
        };
        am.insert(db.orm_db()).await.unwrap();

        let changed = pending::sweep_expired(db.orm_db()).await.unwrap();
        assert_eq!(changed, 1);

        let row = entity::pending_clients::Entity::find()
            .filter(entity::pending_clients::Column::MachineId.eq("machine-D"))
            .one(db.orm_db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "expired");
        // Idempotent: second sweep touches zero rows.
        let _ = now; // silence unused warning when compiled without use
        assert_eq!(pending::sweep_expired(db.orm_db()).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn approval_roundtrip_pending_to_approved() {
        let db = fresh_db().await;
        let snap = HeartbeatSnapshot {
            machine_id: "m1",
            user_token: "u1",
            hostname: Some("h1"),
            device_os: None,
            easytier_version: None,
            client_url: None,
        };

        // 1. Unknown token → pending
        assert_eq!(
            pending::record_unknown_token(db.orm_db(), snap).await.unwrap(),
            HeartbeatGate::Pending
        );

        // 2. Admin approves the row manually.
        let row = entity::pending_clients::Entity::find()
            .filter(entity::pending_clients::Column::MachineId.eq("m1"))
            .one(db.orm_db())
            .await
            .unwrap()
            .unwrap();
        let now = chrono::Utc::now().fixed_offset();
        let mut am: entity::pending_clients::ActiveModel = row.into();
        am.status = Set("approved".into());
        am.approved_at = Set(Some(now));
        am.updated_at = Set(now);
        am.update(db.orm_db()).await.unwrap();

        // 3. Next heartbeat gets through as approved.
        let snap2 = HeartbeatSnapshot {
            machine_id: "m1",
            user_token: "u1",
            hostname: Some("h1"),
            device_os: None,
            easytier_version: None,
            client_url: None,
        };
        let gate = pending::reconcile_known_user(db.orm_db(), snap2).await.unwrap();
        assert_eq!(gate, HeartbeatGate::Approved);
    }
}
