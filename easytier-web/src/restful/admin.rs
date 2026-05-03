//! Admin binding + client approval REST endpoints.
//!
//! Routes under `/api/v1/admin/*`:
//!   * `GET  /bind-status`                                   (no auth)
//!   * `GET  /first-bind-token`                              (no auth, only when no admin bound)
//!   * `POST /bind`                                          (no auth — consumes a bind token)
//!   * `GET  /admins`                                        (admin only)
//!   * `POST /admins/:user_id/revoke`                        (admin only)
//!   * `POST /invite-admin`                                  (admin only)
//!   * `POST /bind-tokens/:id/revoke`                        (admin only)
//!   * `GET  /pending-clients?status=pending|approved|...`   (admin only)
//!   * `POST /pending-clients/:id/approve`                   (admin only)
//!   * `POST /pending-clients/:id/extend`                    (admin only)
//!   * `POST /pending-clients/:id/reject`                    (admin only)
//!   * `POST /pending-clients/:id/revoke`                    (admin only)
//!   * `DELETE /pending-clients/:id`                         (admin only)
//!   * `POST /join-urls`                                     (admin only)

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query},
    http::StatusCode,
    routing::{delete, get, post},
};
use axum_login::{AuthUser, AuthzBackend, login_required};
use rand::RngCore;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel,
    PaginatorTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use sqlx::types::chrono::{self, DateTime, FixedOffset, Utc};
use ::chrono::Duration;

use crate::db::{UserIdInDb, entity};
use crate::restful::{
    AppStateInner, HttpHandleError, convert_db_error, other_error,
    users::{AuthSession, Backend, Credentials, Permission},
};

// --------------------------------------------------------------------------
// Router
// --------------------------------------------------------------------------

pub fn router() -> Router<AppStateInner> {
    let protected = Router::new()
        .route("/api/v1/admin/admins", get(list_admins))
        .route(
            "/api/v1/admin/admins/:user_id/revoke",
            post(revoke_admin),
        )
        .route("/api/v1/admin/invite-admin", post(invite_admin))
        .route(
            "/api/v1/admin/bind-tokens/:id/revoke",
            post(revoke_bind_token),
        )
        .route("/api/v1/admin/pending-clients", get(list_pending_clients))
        .route(
            "/api/v1/admin/pending-clients/:id/approve",
            post(approve_pending),
        )
        .route(
            "/api/v1/admin/pending-clients/:id/extend",
            post(extend_pending),
        )
        .route(
            "/api/v1/admin/pending-clients/:id/reject",
            post(reject_pending),
        )
        .route(
            "/api/v1/admin/pending-clients/:id/revoke",
            post(revoke_approval),
        )
        .route("/api/v1/admin/pending-clients/:id", delete(delete_pending))
        .route("/api/v1/admin/join-urls", post(create_join_url))
        .route_layer(login_required!(Backend));

    Router::new()
        .merge(protected)
        .route("/api/v1/admin/bind-status", get(bind_status))
        .route("/api/v1/admin/bind", post(bind_admin))
}

// --------------------------------------------------------------------------
// bind-status / bind  (no auth)
// --------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
pub struct BindStatusResp {
    pub has_any_admin: bool,
    pub first_bind_token: Option<String>,
}

async fn bind_status(
    auth_session: AuthSession,
) -> Result<Json<BindStatusResp>, HttpHandleError> {
    let db = auth_session.backend.db().orm_db();
    let has_any_admin = count_admins(db).await.map_err(convert_db_error)? > 0;

    // Only expose the first-admin token when the server has NO admins at all.
    // Subsequent tokens are issued via /invite-admin (requires auth).
    let first_bind_token = if has_any_admin {
        None
    } else {
        find_active_first_bind_token(db).await.map_err(convert_db_error)?
    };

    Ok(Json(BindStatusResp {
        has_any_admin,
        first_bind_token,
    }))
}

#[derive(Debug, Deserialize)]
pub struct BindAdminRequest {
    pub username: String,
    pub password: String,
    pub bind_token: String,
}

async fn bind_admin(
    mut auth_session: AuthSession,
    Json(req): Json<BindAdminRequest>,
) -> Result<Json<serde_json::Value>, HttpHandleError> {
    let backend = auth_session.backend.clone();
    let db = backend.db().orm_db();

    // 1. Validate the bind token.
    let now = chrono::Utc::now().fixed_offset();
    let token_row = entity::admin_bind_tokens::Entity::find()
        .filter(entity::admin_bind_tokens::Column::Token.eq(req.bind_token.clone()))
        .one(db)
        .await
        .map_err(convert_db_error)?
        .ok_or_else(|| bad_req("invalid bind token"))?;

    if token_row.revoked {
        return Err(bad_req("bind token has been revoked"));
    }
    if token_row.used_count >= token_row.max_uses {
        return Err(bad_req("bind token has been fully consumed"));
    }
    if let Some(exp) = token_row.expires_at {
        if exp < now {
            return Err(bad_req("bind token has expired"));
        }
    }

    // 2. Find-or-create the user. If an existing user with this username exists
    //    and the password matches, we promote them. Otherwise we create a new
    //    user row.
    let user_model = match backend
        .db()
        .get_user_id(&req.username)
        .await
        .map_err(convert_db_error)?
    {
        Some(existing_id) => {
            // Verify the password matches an existing account to avoid admin takeover.
            let existing = entity::users::Entity::find_by_id(existing_id)
                .one(db)
                .await
                .map_err(convert_db_error)?
                .ok_or_else(|| internal_err("user vanished"))?;
            let password = req.password.clone();
            let hash = existing.password.clone();
            let verify_ok = tokio::task::spawn_blocking(move || {
                password_auth::verify_password(password, &hash).is_ok()
            })
            .await
            .map_err(|e| internal_err(format!("{e}")))?;
            if !verify_ok {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    other_error("username exists but password is incorrect").into(),
                ));
            }
            existing
        }
        None => {
            let hashed = {
                let password = req.password.clone();
                tokio::task::spawn_blocking(move || password_auth::generate_hash(password))
                    .await
                    .map_err(|e| internal_err(format!("{e}")))?
            };
            backend
                .db()
                .create_user_and_join_users_group(&req.username, hashed)
                .await
                .map_err(convert_db_error)?
        }
    };

    // 3. Attach user to 'admins' group if not already.
    ensure_user_in_admins_group(db, user_model.id)
        .await
        .map_err(convert_db_error)?;

    // 4. Insert admin_bindings row if missing.
    let existing_binding = entity::admin_bindings::Entity::find()
        .filter(entity::admin_bindings::Column::UserId.eq(user_model.id))
        .one(db)
        .await
        .map_err(convert_db_error)?;
    if existing_binding.is_none() {
        let binding = entity::admin_bindings::ActiveModel {
            user_id: Set(user_model.id),
            bound_by_user_id: Set(token_row.issued_by_user_id),
            bound_at: Set(now),
            ..Default::default()
        };
        binding.insert(db).await.map_err(convert_db_error)?;
    }

    // 5. Bump token usage / revoke if exhausted.
    let mut token_am = token_row.clone().into_active_model();
    let new_count = token_row.used_count + 1;
    token_am.used_count = Set(new_count);
    if new_count >= token_row.max_uses {
        token_am.revoked = Set(true);
    }
    token_am.update(db).await.map_err(convert_db_error)?;

    // 6. Establish the login session.
    let user = auth_session
        .authenticate(Credentials {
            username: req.username.clone(),
            password: req.password.clone(),
        })
        .await
        .map_err(|e| internal_err(format!("authenticate: {e:?}")))?
        .ok_or_else(|| internal_err("user vanished after create"))?;
    auth_session
        .login(&user)
        .await
        .map_err(|e| internal_err(format!("login: {e:?}")))?;

    Ok(Json(serde_json::json!({
        "user_id": user_model.id,
        "username": user_model.username,
    })))
}

// --------------------------------------------------------------------------
// /admins — list / revoke
// --------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct AdminItem {
    pub user_id: i32,
    pub username: String,
    pub bound_by_user_id: Option<i32>,
    pub bound_by_username: Option<String>,
    pub bound_at: DateTime<FixedOffset>,
}

async fn list_admins(
    auth_session: AuthSession,
) -> Result<Json<Vec<AdminItem>>, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();

    let rows = entity::admin_bindings::Entity::find()
        .order_by_asc(entity::admin_bindings::Column::BoundAt)
        .all(db)
        .await
        .map_err(convert_db_error)?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let user = entity::users::Entity::find_by_id(r.user_id)
            .one(db)
            .await
            .map_err(convert_db_error)?;
        let bound_by_username = match r.bound_by_user_id {
            Some(id) => entity::users::Entity::find_by_id(id)
                .one(db)
                .await
                .map_err(convert_db_error)?
                .map(|u| u.username),
            None => None,
        };
        if let Some(u) = user {
            out.push(AdminItem {
                user_id: u.id,
                username: u.username,
                bound_by_user_id: r.bound_by_user_id,
                bound_by_username,
                bound_at: r.bound_at,
            });
        }
    }
    Ok(Json(out))
}

async fn revoke_admin(
    auth_session: AuthSession,
    Path(user_id): Path<i32>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();

    let admin_count = count_admins(db).await.map_err(convert_db_error)?;
    if admin_count <= 1 {
        return Err(bad_req("cannot revoke the last administrator"));
    }

    // Delete admin_bindings row.
    entity::admin_bindings::Entity::delete_many()
        .filter(entity::admin_bindings::Column::UserId.eq(user_id))
        .exec(db)
        .await
        .map_err(convert_db_error)?;

    // Remove user from 'admins' group.
    let admins_group = match find_group_id(db, "admins").await.map_err(convert_db_error)? {
        Some(id) => id,
        None => return Ok(StatusCode::NO_CONTENT),
    };
    entity::users_groups::Entity::delete_many()
        .filter(entity::users_groups::Column::UserId.eq(user_id))
        .filter(entity::users_groups::Column::GroupId.eq(admins_group))
        .exec(db)
        .await
        .map_err(convert_db_error)?;

    Ok(StatusCode::NO_CONTENT)
}

// --------------------------------------------------------------------------
// /invite-admin + /bind-tokens/:id/revoke
// --------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct InviteAdminRequest {
    pub max_uses: Option<i32>,
    pub expires_in_seconds: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct InviteAdminResponse {
    pub id: i32,
    pub token: String,
}

async fn invite_admin(
    auth_session: AuthSession,
    Json(req): Json<InviteAdminRequest>,
) -> Result<Json<InviteAdminResponse>, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();
    let current = auth_session.user.as_ref().map(|u| u.id());

    let token = random_hex(32);
    let now = chrono::Utc::now().fixed_offset();
    let expires_at = req.expires_in_seconds.and_then(|s| {
        Utc::now()
            .checked_add_signed(Duration::seconds(s))
            .map(|t| t.fixed_offset())
    });

    let am = entity::admin_bind_tokens::ActiveModel {
        token: Set(token.clone()),
        issued_by_user_id: Set(current),
        max_uses: Set(req.max_uses.unwrap_or(1).max(1)),
        used_count: Set(0),
        expires_at: Set(expires_at),
        revoked: Set(false),
        created_at: Set(now),
        ..Default::default()
    };
    let res = am.insert(db).await.map_err(convert_db_error)?;

    Ok(Json(InviteAdminResponse {
        id: res.id,
        token,
    }))
}

async fn revoke_bind_token(
    auth_session: AuthSession,
    Path(id): Path<i32>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();
    let row = entity::admin_bind_tokens::Entity::find_by_id(id)
        .one(db)
        .await
        .map_err(convert_db_error)?
        .ok_or_else(|| not_found("bind token not found"))?;
    let mut am = row.into_active_model();
    am.revoked = Set(true);
    am.update(db).await.map_err(convert_db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

// --------------------------------------------------------------------------
// /pending-clients
// --------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ListPendingQuery {
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PendingClientItem {
    pub id: i32,
    pub machine_id: String,
    pub user_token: String,
    pub hostname: Option<String>,
    pub device_os: Option<String>,
    pub easytier_version: Option<String>,
    pub client_url: Option<String>,
    pub status: String,
    pub approved_by_user_id: Option<i32>,
    pub approved_by_username: Option<String>,
    pub approved_at: Option<DateTime<FixedOffset>>,
    pub expires_at: Option<DateTime<FixedOffset>>,
    pub note: Option<String>,
    pub created_at: DateTime<FixedOffset>,
    pub updated_at: DateTime<FixedOffset>,
}

async fn list_pending_clients(
    auth_session: AuthSession,
    Query(q): Query<ListPendingQuery>,
) -> Result<Json<Vec<PendingClientItem>>, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();

    let status_filter = q.status.as_deref().unwrap_or("pending");
    let mut query = entity::pending_clients::Entity::find();
    if status_filter != "all" {
        query = query.filter(entity::pending_clients::Column::Status.eq(status_filter));
    }
    let rows = query
        .order_by_desc(entity::pending_clients::Column::CreatedAt)
        .all(db)
        .await
        .map_err(convert_db_error)?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let approved_by_username = match r.approved_by_user_id {
            Some(id) => entity::users::Entity::find_by_id(id)
                .one(db)
                .await
                .map_err(convert_db_error)?
                .map(|u| u.username),
            None => None,
        };
        out.push(PendingClientItem {
            id: r.id,
            machine_id: r.machine_id,
            user_token: r.user_token,
            hostname: r.hostname,
            device_os: r.device_os,
            easytier_version: r.easytier_version,
            client_url: r.client_url,
            status: r.status,
            approved_by_user_id: r.approved_by_user_id,
            approved_by_username,
            approved_at: r.approved_at,
            expires_at: r.expires_at,
            note: r.note,
            created_at: r.created_at,
            updated_at: r.updated_at,
        });
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize, Default)]
pub struct ApproveRequest {
    pub expires_at: Option<DateTime<FixedOffset>>,
    pub expires_in_seconds: Option<i64>,
    pub note: Option<String>,
}

async fn approve_pending(
    auth_session: AuthSession,
    Path(id): Path<i32>,
    Json(req): Json<ApproveRequest>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();
    let admin_id = auth_session.user.as_ref().map(|u| u.id());

    let row = find_pending(db, id).await?;
    let now = chrono::Utc::now().fixed_offset();

    let expires_at = resolve_expires_at(req.expires_at, req.expires_in_seconds);

    let mut am = row.into_active_model();
    am.status = Set(entity::pending_clients::STATUS_APPROVED.to_string());
    am.approved_by_user_id = Set(admin_id);
    am.approved_at = Set(Some(now));
    am.expires_at = Set(expires_at);
    if let Some(n) = req.note {
        am.note = Set(Some(n));
    }
    am.updated_at = Set(now);
    am.update(db).await.map_err(convert_db_error)?;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ExtendRequest {
    pub expires_at: Option<DateTime<FixedOffset>>,
    pub expires_in_seconds: Option<i64>,
}

async fn extend_pending(
    auth_session: AuthSession,
    Path(id): Path<i32>,
    Json(req): Json<ExtendRequest>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();

    let row = find_pending(db, id).await?;
    let now = chrono::Utc::now().fixed_offset();
    let expires_at = resolve_expires_at(req.expires_at, req.expires_in_seconds);

    let mut am = row.into_active_model();
    am.expires_at = Set(expires_at);
    // Bring back from expired if it was.
    am.status = Set(entity::pending_clients::STATUS_APPROVED.to_string());
    am.updated_at = Set(now);
    am.update(db).await.map_err(convert_db_error)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn reject_pending(
    auth_session: AuthSession,
    Path(id): Path<i32>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();

    let row = find_pending(db, id).await?;
    let now = chrono::Utc::now().fixed_offset();
    let mut am = row.into_active_model();
    am.status = Set(entity::pending_clients::STATUS_REJECTED.to_string());
    am.updated_at = Set(now);
    am.update(db).await.map_err(convert_db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_approval(
    auth_session: AuthSession,
    Path(id): Path<i32>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();
    let row = find_pending(db, id).await?;
    let now = chrono::Utc::now().fixed_offset();
    let mut am = row.into_active_model();
    am.status = Set(entity::pending_clients::STATUS_EXPIRED.to_string());
    am.updated_at = Set(now);
    am.update(db).await.map_err(convert_db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_pending(
    auth_session: AuthSession,
    Path(id): Path<i32>,
) -> Result<StatusCode, HttpHandleError> {
    require_admin(&auth_session).await?;
    let db = auth_session.backend.db().orm_db();
    let row = find_pending(db, id).await?;
    if row.status == entity::pending_clients::STATUS_APPROVED {
        return Err(bad_req(
            "cannot delete an active approved client; revoke first",
        ));
    }
    entity::pending_clients::Entity::delete_by_id(id)
        .exec(db)
        .await
        .map_err(convert_db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

// --------------------------------------------------------------------------
// /join-urls
// --------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct JoinUrlRequest {
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JoinUrlResponse {
    pub user_token: String,
    pub username: String,
}

/// Generates a fresh "guest" user in the `users` group and returns a token the
/// client can use in `config_server_url` (path segment / heartbeat token). The
/// web console / mobile caller is responsible for rendering the actual
/// `easytier://join?...` URL since it knows its own externally-reachable
/// config-server host:port.
async fn create_join_url(
    auth_session: AuthSession,
    Json(req): Json<JoinUrlRequest>,
) -> Result<Json<JoinUrlResponse>, HttpHandleError> {
    require_admin(&auth_session).await?;
    let backend = auth_session.backend.clone();

    let prefix = req.label.unwrap_or_else(|| "guest".to_string());
    let token = format!("{}-{}", sanitize_label(&prefix), random_hex(8));

    let created = backend
        .db()
        .auto_create_user(&token)
        .await
        .map_err(convert_db_error)?;

    Ok(Json(JoinUrlResponse {
        user_token: token,
        username: created.username,
    }))
}

// --------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------

async fn require_admin(auth_session: &AuthSession) -> Result<(), HttpHandleError> {
    let user = auth_session
        .user
        .as_ref()
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, other_error("not logged in").into()))?;
    let perms = auth_session
        .backend
        .get_group_permissions(user)
        .await
        .map_err(|e| internal_err(format!("{e:?}")))?;
    if !perms.contains(&Permission::from("admin_approve")) {
        return Err((StatusCode::FORBIDDEN, other_error("admin only").into()));
    }
    Ok(())
}

async fn find_pending(
    db: &DatabaseConnection,
    id: i32,
) -> Result<entity::pending_clients::Model, HttpHandleError> {
    entity::pending_clients::Entity::find_by_id(id)
        .one(db)
        .await
        .map_err(convert_db_error)?
        .ok_or_else(|| not_found("pending client not found"))
}

async fn count_admins(db: &DatabaseConnection) -> Result<u64, sea_orm::DbErr> {
    entity::admin_bindings::Entity::find().count(db).await
}

async fn find_active_first_bind_token(
    db: &DatabaseConnection,
) -> Result<Option<String>, sea_orm::DbErr> {
    let now = chrono::Utc::now().fixed_offset();
    let row = entity::admin_bind_tokens::Entity::find()
        .filter(entity::admin_bind_tokens::Column::Revoked.eq(false))
        .filter(entity::admin_bind_tokens::Column::IssuedByUserId.is_null())
        .order_by_asc(entity::admin_bind_tokens::Column::Id)
        .one(db)
        .await?;
    Ok(row.and_then(|r| {
        if r.used_count >= r.max_uses {
            return None;
        }
        if let Some(exp) = r.expires_at {
            if exp < now {
                return None;
            }
        }
        Some(r.token)
    }))
}

async fn find_group_id(
    db: &DatabaseConnection,
    name: &str,
) -> Result<Option<i32>, sea_orm::DbErr> {
    entity::groups::Entity::find()
        .filter(entity::groups::Column::Name.eq(name))
        .one(db)
        .await
        .map(|o| o.map(|g| g.id))
}

async fn ensure_user_in_admins_group(
    db: &DatabaseConnection,
    user_id: i32,
) -> Result<(), sea_orm::DbErr> {
    let admins_group = match find_group_id(db, "admins").await? {
        Some(id) => id,
        None => return Ok(()),
    };
    let existing = entity::users_groups::Entity::find()
        .filter(entity::users_groups::Column::UserId.eq(user_id))
        .filter(entity::users_groups::Column::GroupId.eq(admins_group))
        .one(db)
        .await?;
    if existing.is_none() {
        let am = entity::users_groups::ActiveModel {
            user_id: Set(user_id),
            group_id: Set(admins_group),
            ..Default::default()
        };
        entity::users_groups::Entity::insert(am).exec(db).await?;
    }
    Ok(())
}

fn resolve_expires_at(
    explicit: Option<DateTime<FixedOffset>>,
    relative_secs: Option<i64>,
) -> Option<DateTime<FixedOffset>> {
    if let Some(t) = explicit {
        return Some(t);
    }
    relative_secs.and_then(|s| {
        Utc::now()
            .checked_add_signed(Duration::seconds(s))
            .map(|t| t.fixed_offset())
    })
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    let mut s = String::with_capacity(buf.len() * 2);
    for b in &buf {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn sanitize_label(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect()
}

fn bad_req(msg: impl ToString) -> HttpHandleError {
    (StatusCode::BAD_REQUEST, other_error(msg).into())
}
fn not_found(msg: impl ToString) -> HttpHandleError {
    (StatusCode::NOT_FOUND, other_error(msg).into())
}
fn internal_err(msg: impl ToString) -> HttpHandleError {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        other_error(msg).into(),
    )
}

// Silence unused-import warnings for items re-exported above when compiling without
// the tests module.
#[allow(dead_code)]
fn _types_force_used(_: UserIdInDb, _: Arc<()>) {}
