// Adds multi-admin binding + client approval workflow.
//
// Introduces three tables:
//   admin_bindings        — users who have been granted admin role
//   admin_bind_tokens     — one-shot / multi-use invitation tokens
//   pending_clients       — connected clients awaiting / granted / rejected admin approval
//
// Seeds:
//   * a crypto-random first-admin bind token (max_uses=1)
//   * 'admin_approve' permission attached to the 'admins' group
//
// Grandfather pass:
//   Existing (user_id, device_id) pairs from user_running_network_configs are
//   marked approved in pending_clients with empty user_token. The runtime
//   heartbeat handler back-fills the real token on first post-upgrade heartbeat,
//   keeping the old cluster online with zero client-side changes.

use rand::RngCore;
use sea_orm_migration::prelude::*;
use sqlx::types::chrono;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20260423_000003_admin_binding_and_pending"
    }
}

fn generate_bind_token() -> String {
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    let mut out = String::with_capacity(buf.len() * 2);
    for b in &buf {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();

        // 1. Create new tables.
        db.execute_unprepared(
            r#"
            CREATE TABLE IF NOT EXISTS admin_bindings (
                id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
                user_id INTEGER NOT NULL UNIQUE,
                bound_by_user_id INTEGER,
                bound_at TEXT NOT NULL,
                CONSTRAINT fk_admin_bindings_user_id_to_users_id
                    FOREIGN KEY (user_id) REFERENCES users(id)
                    ON DELETE CASCADE
                    ON UPDATE CASCADE
            );

            CREATE TABLE IF NOT EXISTS admin_bind_tokens (
                id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
                token TEXT NOT NULL UNIQUE,
                issued_by_user_id INTEGER,
                max_uses INTEGER NOT NULL DEFAULT 1,
                used_count INTEGER NOT NULL DEFAULT 0,
                expires_at TEXT,
                revoked BOOLEAN NOT NULL DEFAULT FALSE,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS pending_clients (
                id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
                machine_id TEXT NOT NULL,
                user_token TEXT NOT NULL,
                hostname TEXT,
                device_os TEXT,
                easytier_version TEXT,
                client_url TEXT,
                status TEXT NOT NULL,
                approved_by_user_id INTEGER,
                approved_at TEXT,
                expires_at TEXT,
                note TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE UNIQUE INDEX IF NOT EXISTS idx_pending_clients_machine_token
                ON pending_clients(machine_id, user_token);
            CREATE INDEX IF NOT EXISTS idx_pending_clients_status
                ON pending_clients(status);
            CREATE INDEX IF NOT EXISTS idx_pending_clients_expires_at
                ON pending_clients(expires_at);
            "#,
        )
        .await?;

        // 2. Seed the first-admin bind token.
        let now = chrono::Utc::now().to_rfc3339();
        let token = generate_bind_token();
        let seed_sql = format!(
            "INSERT INTO admin_bind_tokens \
             (token, issued_by_user_id, max_uses, used_count, expires_at, revoked, created_at) \
             VALUES ('{}', NULL, 1, 0, NULL, FALSE, '{}');",
            token, now
        );
        db.execute_unprepared(&seed_sql).await?;

        // 3. Ensure the 'admin_approve' permission exists and is granted to 'admins'.
        db.execute_unprepared(
            r#"
            INSERT OR IGNORE INTO permissions (name) VALUES ('admin_approve');

            INSERT INTO groups_permissions (group_id, permission_id)
            SELECT g.id, p.id
            FROM groups g, permissions p
            WHERE g.name = 'admins' AND p.name = 'admin_approve'
              AND NOT EXISTS (
                SELECT 1 FROM groups_permissions gp
                WHERE gp.group_id = g.id AND gp.permission_id = p.id
              );
            "#,
        )
        .await?;

        // 4. Grandfather existing (user_id, device_id) pairs → approved pending_clients
        //    rows with empty user_token. Heartbeat handler back-fills the real token.
        let grandfather_sql = format!(
            r#"
            INSERT INTO pending_clients (
                machine_id, user_token, hostname, device_os, easytier_version,
                client_url, status, approved_by_user_id, approved_at, expires_at,
                note, created_at, updated_at
            )
            SELECT DISTINCT
                urnc.device_id,
                '',
                NULL, NULL, NULL, NULL,
                'approved',
                NULL,
                '{now}',
                NULL,
                'grandfathered on upgrade',
                '{now}',
                '{now}'
            FROM user_running_network_configs urnc
            WHERE NOT EXISTS (
                SELECT 1 FROM pending_clients pc
                WHERE pc.machine_id = urnc.device_id AND pc.user_token = ''
            );
            "#,
            now = now
        );
        db.execute_unprepared(&grandfather_sql).await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(
            r#"
            DROP INDEX IF EXISTS idx_pending_clients_expires_at;
            DROP INDEX IF EXISTS idx_pending_clients_status;
            DROP INDEX IF EXISTS idx_pending_clients_machine_token;
            DROP TABLE IF EXISTS pending_clients;
            DROP TABLE IF EXISTS admin_bind_tokens;
            DROP TABLE IF EXISTS admin_bindings;

            DELETE FROM groups_permissions
            WHERE permission_id IN (SELECT id FROM permissions WHERE name = 'admin_approve');
            DELETE FROM permissions WHERE name = 'admin_approve';
            "#,
        )
        .await?;
        Ok(())
    }
}
