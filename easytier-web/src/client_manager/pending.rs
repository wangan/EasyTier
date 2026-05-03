//! Heartbeat-time gating against the `pending_clients` approval table.
//!
//! This module is **purely server-side** — clients don't know they're being
//! gated. The gate lives in front of the RunNetworkInstance dispatch so that:
//!
//!   * Old-version clients that haven't been approved still get `Ok` heartbeat
//!     responses; they just receive no network configuration to apply.
//!   * Clients grandfathered during the upgrade migration transparently
//!     continue to work (their `user_token` gets back-filled on first
//!     post-upgrade heartbeat).
//!   * Approved clients with an `expires_at` past due are flipped to `expired`
//!     at heartbeat time (and a periodic sweeper covers offline clients).

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, IntoActiveModel,
    QueryFilter, Set,
};
use sqlx::types::chrono;

use crate::db::entity::pending_clients as pc;

/// Result of evaluating a heartbeat against the approval table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatGate {
    /// Approved — continue original heartbeat handling (dispatch configs).
    Approved,
    /// Waiting for admin approval (default for new unknown clients).
    Pending,
    /// Admin explicitly rejected this client.
    Rejected,
    /// Was approved, but `expires_at` has passed.
    Expired,
}

impl HeartbeatGate {
    pub fn is_approved(&self) -> bool {
        matches!(self, HeartbeatGate::Approved)
    }
}

/// Details carried from the heartbeat message into the table.
pub struct HeartbeatSnapshot<'a> {
    pub machine_id: &'a str,
    pub user_token: &'a str,
    pub hostname: Option<&'a str>,
    pub device_os: Option<&'a str>,
    pub easytier_version: Option<&'a str>,
    pub client_url: Option<&'a str>,
}

/// Handle a heartbeat for which we **could not resolve a `user_id`**. Records
/// the client as pending and returns `Pending` so the caller can short-circuit.
pub async fn record_unknown_token(
    db: &DatabaseConnection,
    snap: HeartbeatSnapshot<'_>,
) -> Result<HeartbeatGate, DbErr> {
    upsert_pending_row(db, &snap, pc::STATUS_PENDING, /* refresh_meta */ true).await?;
    Ok(HeartbeatGate::Pending)
}

/// Handle a heartbeat for which we resolved a user (either via DB token
/// lookup, auto-create, or webhook). Returns the gate state that should
/// govern whether the caller proceeds with the normal dispatch path.
pub async fn reconcile_known_user(
    db: &DatabaseConnection,
    snap: HeartbeatSnapshot<'_>,
) -> Result<HeartbeatGate, DbErr> {
    // 1. Back-fill any grandfather row (machine_id + empty user_token).
    if let Some(row) = pc::Entity::find()
        .filter(pc::Column::MachineId.eq(snap.machine_id))
        .filter(pc::Column::UserToken.eq(""))
        .one(db)
        .await?
    {
        let now = chrono::Utc::now().fixed_offset();
        let mut am = row.clone().into_active_model();
        am.user_token = Set(snap.user_token.to_string());
        am.updated_at = Set(now);
        if let Some(h) = snap.hostname {
            am.hostname = Set(Some(h.to_string()));
        }
        if let Some(o) = snap.device_os {
            am.device_os = Set(Some(o.to_string()));
        }
        if let Some(v) = snap.easytier_version {
            am.easytier_version = Set(Some(v.to_string()));
        }
        if let Some(u) = snap.client_url {
            am.client_url = Set(Some(u.to_string()));
        }
        am.update(db).await?;
        // Grandfather rows are pre-approved.
        return Ok(HeartbeatGate::Approved);
    }

    // 2. Look up (machine_id, user_token) row; insert pending if absent.
    let existing = pc::Entity::find()
        .filter(pc::Column::MachineId.eq(snap.machine_id))
        .filter(pc::Column::UserToken.eq(snap.user_token))
        .one(db)
        .await?;

    let Some(row) = existing else {
        upsert_pending_row(db, &snap, pc::STATUS_PENDING, true).await?;
        return Ok(HeartbeatGate::Pending);
    };

    // Always refresh metadata so admins see current values.
    let now = chrono::Utc::now().fixed_offset();
    let mut am = row.clone().into_active_model();
    if let Some(h) = snap.hostname {
        am.hostname = Set(Some(h.to_string()));
    }
    if let Some(o) = snap.device_os {
        am.device_os = Set(Some(o.to_string()));
    }
    if let Some(v) = snap.easytier_version {
        am.easytier_version = Set(Some(v.to_string()));
    }
    if let Some(u) = snap.client_url {
        am.client_url = Set(Some(u.to_string()));
    }
    am.updated_at = Set(now);

    let status = row.status.as_str();
    match status {
        s if s == pc::STATUS_APPROVED => {
            if let Some(expires) = row.expires_at {
                if expires < now {
                    am.status = Set(pc::STATUS_EXPIRED.to_string());
                    am.update(db).await?;
                    return Ok(HeartbeatGate::Expired);
                }
            }
            am.update(db).await?;
            Ok(HeartbeatGate::Approved)
        }
        s if s == pc::STATUS_REJECTED => {
            am.update(db).await?;
            Ok(HeartbeatGate::Rejected)
        }
        s if s == pc::STATUS_EXPIRED => {
            am.update(db).await?;
            Ok(HeartbeatGate::Expired)
        }
        _ => {
            // pending or unknown → treat as pending
            am.update(db).await?;
            Ok(HeartbeatGate::Pending)
        }
    }
}

/// Periodic task: flip any `approved` rows whose `expires_at` is in the past
/// to `expired`. Runs on an interval inside ClientManager so that clients who
/// go offline before their expiry still get cleaned up once admins review.
pub async fn sweep_expired(db: &DatabaseConnection) -> Result<u64, DbErr> {
    let now = chrono::Utc::now().fixed_offset();
    let result = pc::Entity::update_many()
        .filter(pc::Column::Status.eq(pc::STATUS_APPROVED))
        .filter(pc::Column::ExpiresAt.is_not_null())
        .filter(pc::Column::ExpiresAt.lt(now))
        .col_expr(
            pc::Column::Status,
            sea_orm::sea_query::Expr::value(pc::STATUS_EXPIRED),
        )
        .col_expr(pc::Column::UpdatedAt, sea_orm::sea_query::Expr::value(now))
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}

async fn upsert_pending_row(
    db: &DatabaseConnection,
    snap: &HeartbeatSnapshot<'_>,
    status: &str,
    refresh_meta: bool,
) -> Result<(), DbErr> {
    let now = chrono::Utc::now().fixed_offset();

    let existing = pc::Entity::find()
        .filter(pc::Column::MachineId.eq(snap.machine_id))
        .filter(pc::Column::UserToken.eq(snap.user_token))
        .one(db)
        .await?;

    match existing {
        Some(row) => {
            if !refresh_meta {
                return Ok(());
            }
            let mut am = row.into_active_model();
            if let Some(h) = snap.hostname {
                am.hostname = Set(Some(h.to_string()));
            }
            if let Some(o) = snap.device_os {
                am.device_os = Set(Some(o.to_string()));
            }
            if let Some(v) = snap.easytier_version {
                am.easytier_version = Set(Some(v.to_string()));
            }
            if let Some(u) = snap.client_url {
                am.client_url = Set(Some(u.to_string()));
            }
            am.updated_at = Set(now);
            am.update(db).await?;
        }
        None => {
            let am = pc::ActiveModel {
                machine_id: Set(snap.machine_id.to_string()),
                user_token: Set(snap.user_token.to_string()),
                hostname: Set(snap.hostname.map(str::to_string)),
                device_os: Set(snap.device_os.map(str::to_string)),
                easytier_version: Set(snap.easytier_version.map(str::to_string)),
                client_url: Set(snap.client_url.map(str::to_string)),
                status: Set(status.to_string()),
                approved_by_user_id: Set(None),
                approved_at: Set(None),
                expires_at: Set(None),
                note: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            };
            am.insert(db).await?;
        }
    }
    Ok(())
}
