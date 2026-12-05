use std::path::Path;

use axum::{
    Form, Json,
    extract::State,
    response::{Html, IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    config::now_myt,
    domain::{
        access_log::list_access_logs,
        auth::{UserRole, authenticate_user},
        booking::{list_event_bookings, list_room_bookings},
        room::list_rooms_with_status,
        supporting::{list_announcements, list_demo_visit_logs, list_feedback, list_reports},
    },
    error::AppError,
    middleware::web_session::{
        clear_web_session, load_web_session, set_web_session, user_template_value,
    },
    state::AppState,
    templates::render_template,
};

fn render_page(state: &AppState, name: &str, ctx: Value) -> Result<Html<String>, AppError> {
    let html = render_template(Path::new(&state.config.templates_dir), name, ctx)?;
    Ok(Html(html))
}

fn base_ctx(path: &str, user: Option<&crate::domain::auth::AuthenticatedUser>) -> Value {
    json!({
        "user": user_template_value(user),
        "current_path": path,
        "current_endpoint": path,
        "curr_date": now_myt().format("%d-%m-%Y").to_string(),
        "announcements": [],
        "page": 1,
        "has_next": false,
        "student": [],
        "staff": [],
        "rooms": [],
        "rbookings": [],
        "ebookings": [],
        "roombookings": [],
        "eventbookings": [],
        "room_bookings": [],
        "event_bookings": [],
        "upcoming_count": 0,
        "total_rooms": 0,
        "available_rooms": 0,
        "active_bookings_count": 0,
        "total_users": 0,
        "logs": [],
        "feedbacks": [],
        "reports": [],
        "demo_logs": [],
    })
}

pub async fn public_home(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let sess = load_web_session(&state, &jar).await.ok().flatten();
    let ctx = base_ctx("/", sess.as_ref().map(|s| &s.user));
    Ok(render_page(&state, "home.html", ctx)?.into_response())
}

pub async fn login_get(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let sess = load_web_session(&state, &jar).await.ok().flatten();
    let ctx = base_ctx("/login", sess.as_ref().map(|s| &s.user));
    Ok(render_page(&state, "login.html", ctx)?.into_response())
}

#[derive(Debug, Deserialize)]
pub struct WebLoginForm {
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "userPassword")]
    pub password: String,
}

pub async fn login_post(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<WebLoginForm>,
) -> Result<Response, AppError> {
    match authenticate_user(&state.db, form.user_id.trim(), &form.password).await {
        Ok(user) => {
            let redirect_to = match user.role {
                UserRole::Student => "/homeStud",
                UserRole::Staff => "/homeStaff",
                UserRole::Admin => "/homeAdmin",
            };
            let jar = set_web_session(&state, jar, &user).await?;
            Ok((jar, Redirect::to(redirect_to)).into_response())
        }
        Err(_) => {
            let ctx = base_ctx("/login", None);
            Ok(render_page(&state, "login.html", ctx)?.into_response())
        }
    }
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    let jar = clear_web_session(&state, jar).await?;
    Ok((jar, Redirect::to("/login")).into_response())
}

pub async fn register_select(State(state): State<AppState>) -> Result<Response, AppError> {
    Ok(render_page(
        &state,
        "registerSelect.html",
        base_ctx("/RegisterSelect", None),
    )?
    .into_response())
}

pub async fn stud_register_get(State(state): State<AppState>) -> Result<Response, AppError> {
    Ok(render_page(&state, "register.html", base_ctx("/studRegister", None))?.into_response())
}

pub async fn staff_register_get(State(state): State<AppState>) -> Result<Response, AppError> {
    Ok(render_page(
        &state,
        "registerStaff.html",
        base_ctx("/staffRegister", None),
    )?
    .into_response())
}

pub async fn student_dashboard(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    let rooms = list_rooms_with_status(&state.db, None, now_myt())
        .await
        .unwrap_or_default();
    let announcements = list_announcements(&state.db).await.unwrap_or_default();
    let rbookings = list_room_bookings(&state.db, &sess.user)
        .await
        .unwrap_or_default();
    let mut ctx = base_ctx("/homeStud", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["upcoming_count"] = json!(rbookings.len());
    ctx["total_rooms"] = json!(rooms.len());
    Ok(render_page(&state, "homeStud.html", ctx)?.into_response())
}

pub async fn staff_dashboard(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    let rooms = list_rooms_with_status(&state.db, None, now_myt())
        .await
        .unwrap_or_default();
    let announcements = list_announcements(&state.db).await.unwrap_or_default();
    let rbookings = list_room_bookings(&state.db, &sess.user)
        .await
        .unwrap_or_default();
    let mut ctx = base_ctx("/homeStaff", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["upcoming_count"] = json!(rbookings.len());
    ctx["total_rooms"] = json!(rooms.len());
    Ok(render_page(&state, "homeStaff.html", ctx)?.into_response())
}

pub async fn my_bookings(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    let rbookings = list_room_bookings(&state.db, &sess.user)
        .await
        .unwrap_or_default();
    let ebookings = list_event_bookings(&state.db, &sess.user)
        .await
        .unwrap_or_default();
    let rooms = list_rooms_with_status(&state.db, None, now_myt())
        .await
        .unwrap_or_default();
    let mut ctx = base_ctx("/MyBookings", Some(&sess.user));
    ctx["rbookings"] = json!(rbookings);
    ctx["ebookings"] = json!(ebookings);
    ctx["room_bookings"] = json!(rbookings);
    ctx["event_bookings"] = json!(ebookings);
    ctx["rooms"] = json!(rooms);
    let tpl = if sess.user.role == UserRole::Staff {
        "staffBookings.html"
    } else {
        "studBookings.html"
    };
    Ok(render_page(&state, tpl, ctx)?.into_response())
}

pub async fn admin_dashboard(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    if sess.user.role != UserRole::Admin {
        return Err(AppError::Forbidden("admin role required".to_string()));
    }
    let rooms = list_rooms_with_status(&state.db, None, now_myt())
        .await
        .unwrap_or_default();
    let announcements = list_announcements(&state.db).await.unwrap_or_default();
    let rbookings = list_room_bookings(&state.db, &sess.user)
        .await
        .unwrap_or_default();
    let mut ctx = base_ctx("/homeAdmin", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["total_rooms"] = json!(rooms.len());
    ctx["active_bookings_count"] = json!(rbookings.len());
    Ok(render_page(&state, "homeAdmin.html", ctx)?.into_response())
}

pub async fn admin_page_stub(
    state: &AppState,
    jar: &CookieJar,
    path: &str,
    template: &str,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(state, jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    if sess.user.role != UserRole::Admin {
        return Err(AppError::Forbidden("admin role required".to_string()));
    }
    let mut ctx = base_ctx(path, Some(&sess.user));
    ctx["rooms"] = json!(
        list_rooms_with_status(&state.db, None, now_myt())
            .await
            .unwrap_or_default()
    );
    ctx["announcements"] = json!(list_announcements(&state.db).await.unwrap_or_default());
    ctx["logs"] = json!(list_access_logs(&state.db).await.unwrap_or_default());
    ctx["feedbacks"] = json!(list_feedback(&state.db).await.unwrap_or_default());
    ctx["reports"] = json!(list_reports(&state.db).await.unwrap_or_default());
    ctx["demo_logs"] = json!(list_demo_visit_logs(&state.db).await.unwrap_or_default());
    Ok(render_page(state, template, ctx)?.into_response())
}

pub async fn manage_rooms(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageRooms", "manageRoom.html").await
}
pub async fn manage_rbookings(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageRBookings", "manageRBooking.html").await
}
pub async fn manage_ebookings(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageEBookings", "manageEBooking.html").await
}
pub async fn manage_announcements(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageAnnouncements", "manageAnnounce.html").await
}
pub async fn manage_faces(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageFaces", "manageFaces.html").await
}
pub async fn view_access_logs(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ViewRoomAccessLog", "AccessLogView.html").await
}
pub async fn manage_reports(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageReport", "ManageReport.html").await
}
pub async fn view_feedback(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ViewFeedback", "ViewFeedback.html").await
}
pub async fn manage_demo_logs(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_stub(&s, &jar, "/ManageDemoLogs", "ManageDemoLogs.html").await
}
pub async fn demo_page(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    Ok(render_page(
        &s,
        "demo.html",
        base_ctx("/demo", sess.as_ref().map(|x| &x.user)),
    )?
    .into_response())
}
pub async fn profile_page(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render_page(&s, "profile.html", base_ctx("/profile", Some(&sess.user)))?.into_response())
}
pub async fn feedback_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render_page(&s, "Feedback.html", base_ctx("/feedback", Some(&sess.user)))?.into_response())
}
pub async fn checkin_qr_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    Ok(render_page(
        &s,
        "checkin_qr.html",
        base_ctx("/checkin/qr", sess.as_ref().map(|x| &x.user)),
    )?
    .into_response())
}
pub async fn ui_pulse() -> Json<Value> {
    Json(json!({ "status": "ok", "timestamp": now_myt().to_string() }))
}
