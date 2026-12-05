use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::{Value, json};

use crate::{
    domain::supporting::{
        Announcement, CreateAnnouncementInput, CreateDemoVisitLogInput, CreateFeedbackInput,
        CreateReportInput, DemoVisitLog, Feedback, Report, UpdateAnnouncementInput,
        clear_demo_visit_logs, create_announcement, create_demo_visit_log, create_feedback,
        create_report, delete_access_log, delete_announcement, delete_demo_visit_log,
        delete_report, list_announcements, list_demo_visit_logs, list_feedback, list_reports,
        update_announcement,
    },
    error::AppError,
    middleware::auth::{AdminUser, AuthUser, SessionOrDevice},
    state::AppState,
};

pub async fn get_announcements(
    State(state): State<AppState>,
) -> Result<Json<Vec<Announcement>>, AppError> {
    Ok(Json(list_announcements(&state.db).await?))
}

pub async fn post_announcement(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Json(payload): Json<CreateAnnouncementInput>,
) -> Result<(StatusCode, Json<Announcement>), AppError> {
    let row = create_announcement(&state.db, &admin.user_id, payload).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn get_feedback(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<Feedback>>, AppError> {
    Ok(Json(list_feedback(&state.db).await?))
}

pub async fn post_feedback(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateFeedbackInput>,
) -> Result<(StatusCode, Json<Feedback>), AppError> {
    let row = create_feedback(&state.db, &auth.user, payload).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn get_reports(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<Report>>, AppError> {
    Ok(Json(list_reports(&state.db).await?))
}

pub async fn post_report(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(payload): Json<CreateReportInput>,
) -> Result<(StatusCode, Json<Report>), AppError> {
    let row = create_report(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn get_demo_visits(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<DemoVisitLog>>, AppError> {
    Ok(Json(list_demo_visit_logs(&state.db).await?))
}

pub async fn post_demo_visit(
    State(state): State<AppState>,
    _caller: SessionOrDevice,
    Json(payload): Json<CreateDemoVisitLogInput>,
) -> Result<(StatusCode, Json<DemoVisitLog>), AppError> {
    let row = create_demo_visit_log(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn patch_announcement(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateAnnouncementInput>,
) -> Result<Json<Announcement>, AppError> {
    let row = update_announcement(&state.db, id, payload).await?;
    Ok(Json(row))
}

pub async fn remove_announcement(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_announcement(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_access_log(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_access_log(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_report(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_report(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_demo_visit(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_demo_visit_log(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn clear_demo_visits(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Value>, AppError> {
    let deleted = clear_demo_visit_logs(&state.db).await?;
    Ok(Json(json!({ "deleted": deleted })))
}
