use std::collections::HashMap;

use axum::{
    Form, Json,
    extract::{Query, State},
    http::HeaderMap,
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
        booking::{BookingStatus, list_event_bookings, list_room_bookings},
        qr::{BookingType, redeem_qr_token},
        room::{RoomStatus, list_rooms_with_status},
        supporting::{list_announcements, list_demo_visit_logs, list_feedback, list_reports},
    },
    error::AppError,
    middleware::web_session::{
        WebSessionRecord, clear_web_session, load_web_session, pop_flashes, set_web_session,
        user_template_value, verify_csrf_token,
    },
    routes::device::set_door_unlock_pulse,
    state::AppState,
    templates::render_from_env,
};

fn render_page(state: &AppState, name: &str, ctx: Value) -> Result<Html<String>, AppError> {
    let html = render_from_env(&state.templates, name, ctx, "", &[])?;
    Ok(Html(html))
}

async fn render_page_for_session(
    state: &AppState,
    jar: &CookieJar,
    sess: Option<&WebSessionRecord>,
    name: &str,
    ctx: Value,
) -> Result<Html<String>, AppError> {
    let csrf = sess.map(|s| s.csrf_token.as_str()).unwrap_or("");
    let flashes = pop_flashes(state, jar).await.unwrap_or_default();
    let html = render_from_env(&state.templates, name, ctx, csrf, &flashes)?;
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
    let (sess_res, rooms_res, ann_res) = tokio::join!(
        load_web_session(&state, &jar),
        list_rooms_with_status(&state.db, None, now_myt()),
        list_announcements(&state.db),
    );
    let sess = sess_res.ok().flatten();
    let rooms = rooms_res.unwrap_or_default();
    let announcements = ann_res.unwrap_or_default();
    let available_rooms = rooms
        .iter()
        .filter(|r| r.room_status == RoomStatus::Available)
        .count();
    let mut ctx = base_ctx("/", sess.as_ref().map(|s| &s.user));
    ctx["rooms"] = json!(rooms);
    ctx["roomlist"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["total_rooms"] = json!(rooms.len());
    ctx["available_rooms"] = json!(available_rooms);
    Ok(
        render_page_for_session(&state, &jar, sess.as_ref(), "home.html", ctx)
            .await?
            .into_response(),
    )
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
        Err(err) => {
            let mut ctx = base_ctx("/login", None);
            let msg = match err {
                AppError::AccountNotApproved(status) => {
                    format!("Your account is currently {status}. Please wait for admin approval.")
                }
                _ => "Invalid User ID or password.".to_string(),
            };
            ctx["login_error"] = json!(msg);
            Ok(render_page(&state, "login.html", ctx)?.into_response())
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct CsrfForm {
    #[serde(default)]
    pub csrf_token: String,
}

fn extract_csrf_candidate(headers: &HeaderMap, form_token: &str) -> String {
    if !form_token.trim().is_empty() {
        return form_token.trim().to_string();
    }
    headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub async fn logout(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    form: Result<Form<CsrfForm>, axum::extract::rejection::FormRejection>,
) -> Result<Response, AppError> {
    if let Some(sess) = load_web_session(&state, &jar).await? {
        let form_tok = form.map(|Form(f)| f.csrf_token).unwrap_or_default();
        let candidate = extract_csrf_candidate(&headers, &form_tok);
        verify_csrf_token(&sess, &candidate)?;
    }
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
    if sess.user.role != UserRole::Student {
        return Err(AppError::Forbidden("Student role required".to_string()));
    }
    let (rooms_res, ann_res, rb_res, eb_res, face_res) = tokio::join!(
        list_rooms_with_status(&state.db, None, now_myt()),
        list_announcements(&state.db),
        list_room_bookings(&state.db, &sess.user),
        list_event_bookings(&state.db, &sess.user),
        sqlx::query_scalar::<_, bool>(
            r#"SELECT EXISTS(SELECT 1 FROM registeredfaces WHERE "StudID" = $1 OR "StaffID" = $1)"#,
        )
        .bind(&sess.user.user_id)
        .fetch_one(&state.db),
    );
    let rooms = rooms_res.unwrap_or_default();
    let announcements = ann_res.unwrap_or_default();
    let rbookings = rb_res.unwrap_or_default();
    let ebookings = eb_res.unwrap_or_default();
    let reg_face_exist = face_res.unwrap_or(false);
    let upcoming_count = rbookings
        .iter()
        .filter(|b| b.rbook_status == BookingStatus::Upcoming)
        .count()
        + ebookings
            .iter()
            .filter(|b| b.ebook_status == BookingStatus::Upcoming)
            .count();
    let mut ctx = base_ctx("/homeStud", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["roomlist"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["ebookings"] = json!(ebookings);
    ctx["roombookings"] = json!(rbookings);
    ctx["eventbookings"] = json!(ebookings);
    ctx["regFaceExist"] = json!(reg_face_exist);
    ctx["upcoming_count"] = json!(upcoming_count);
    ctx["total_rooms"] = json!(rooms.len());
    Ok(
        render_page_for_session(&state, &jar, Some(&sess), "homeStud.html", ctx)
            .await?
            .into_response(),
    )
}

pub async fn staff_dashboard(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    if sess.user.role != UserRole::Staff {
        return Err(AppError::Forbidden("Staff role required".to_string()));
    }
    let (rooms_res, ann_res, rb_res, eb_res, face_res) = tokio::join!(
        list_rooms_with_status(&state.db, None, now_myt()),
        list_announcements(&state.db),
        list_room_bookings(&state.db, &sess.user),
        list_event_bookings(&state.db, &sess.user),
        sqlx::query_scalar::<_, bool>(
            r#"SELECT EXISTS(SELECT 1 FROM registeredfaces WHERE "StudID" = $1 OR "StaffID" = $1)"#,
        )
        .bind(&sess.user.user_id)
        .fetch_one(&state.db),
    );
    let rooms = rooms_res.unwrap_or_default();
    let announcements = ann_res.unwrap_or_default();
    let rbookings = rb_res.unwrap_or_default();
    let ebookings = eb_res.unwrap_or_default();
    let reg_face_exist = face_res.unwrap_or(false);
    let upcoming_count = rbookings
        .iter()
        .filter(|b| b.rbook_status == BookingStatus::Upcoming)
        .count()
        + ebookings
            .iter()
            .filter(|b| b.ebook_status == BookingStatus::Upcoming)
            .count();
    let mut ctx = base_ctx("/homeStaff", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["roomlist"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["ebookings"] = json!(ebookings);
    ctx["roombookings"] = json!(rbookings);
    ctx["eventbookings"] = json!(ebookings);
    ctx["regFaceExist"] = json!(reg_face_exist);
    ctx["upcoming_count"] = json!(upcoming_count);
    ctx["total_rooms"] = json!(rooms.len());
    Ok(
        render_page_for_session(&state, &jar, Some(&sess), "homeStaff.html", ctx)
            .await?
            .into_response(),
    )
}

pub async fn my_bookings(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&state, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    let (rb_res, eb_res, rooms_res) = tokio::join!(
        list_room_bookings(&state.db, &sess.user),
        list_event_bookings(&state.db, &sess.user),
        list_rooms_with_status(&state.db, None, now_myt()),
    );
    let rbookings = rb_res.unwrap_or_default();
    let ebookings = eb_res.unwrap_or_default();
    let rooms = rooms_res.unwrap_or_default();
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
    Ok(render_page_for_session(&state, &jar, Some(&sess), tpl, ctx)
        .await?
        .into_response())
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
    let (rooms_res, ann_res, rb_res, eb_res, logs_res) = tokio::join!(
        list_rooms_with_status(&state.db, None, now_myt()),
        list_announcements(&state.db),
        list_room_bookings(&state.db, &sess.user),
        list_event_bookings(&state.db, &sess.user),
        list_access_logs(&state.db),
    );
    let rooms = rooms_res.unwrap_or_default();
    let announcements = ann_res.unwrap_or_default();
    let rbookings = rb_res.unwrap_or_default();
    let ebookings = eb_res.unwrap_or_default();
    let logs = logs_res.unwrap_or_default();
    let available_rooms_count = rooms
        .iter()
        .filter(|r| format!("{:?}", r.room_status) != "Maintenance")
        .count();
    let upcoming_room_count = rbookings
        .iter()
        .filter(|b| format!("{:?}", b.rbook_status) == "Upcoming")
        .count();
    let upcoming_event_count = ebookings
        .iter()
        .filter(|b| format!("{:?}", b.ebook_status) == "Upcoming")
        .count();
    let pending_approvals_count = upcoming_room_count + upcoming_event_count;
    let total_bookings = rbookings.len() + ebookings.len();
    let utilization_pct = if rooms.is_empty() {
        0
    } else {
        ((total_bookings * 100) / (rooms.len() * 4)).min(100)
    };
    let mut ctx = base_ctx("/homeAdmin", Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["roomlist"] = json!(rooms);
    ctx["announcements"] = json!(announcements);
    ctx["rbookings"] = json!(rbookings);
    ctx["roombookings"] = json!(rbookings);
    ctx["eventbookings"] = json!(ebookings);
    ctx["total_rooms"] = json!(rooms.len());
    ctx["available_rooms_count"] = json!(available_rooms_count);
    ctx["pending_approvals_count"] = json!(pending_approvals_count);
    ctx["verified_entries_count"] = json!(logs.len());
    ctx["utilization_pct"] = json!(utilization_pct);
    ctx["active_bookings_count"] = json!(total_bookings);
    Ok(
        render_page_for_session(&state, &jar, Some(&sess), "homeAdmin.html", ctx)
            .await?
            .into_response(),
    )
}

pub async fn admin_page_with_data(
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
    let (rooms_res, rb_res, eb_res, ann_res, logs_res, fb_res, rep_res, demo_res) = tokio::join!(
        list_rooms_with_status(&state.db, None, now_myt()),
        list_room_bookings(&state.db, &sess.user),
        list_event_bookings(&state.db, &sess.user),
        list_announcements(&state.db),
        list_access_logs(&state.db),
        list_feedback(&state.db),
        list_reports(&state.db),
        list_demo_visit_logs(&state.db),
    );
    let rooms = rooms_res.unwrap_or_default();
    let rbookings = rb_res.unwrap_or_default();
    let ebookings = eb_res.unwrap_or_default();
    let mut ctx = base_ctx(path, Some(&sess.user));
    ctx["rooms"] = json!(rooms);
    ctx["rbookings"] = json!(rbookings);
    ctx["ebookings"] = json!(ebookings);
    ctx["roombookings"] = json!(rbookings);
    ctx["eventbookings"] = json!(ebookings);
    ctx["room_bookings"] = json!(rbookings);
    ctx["event_bookings"] = json!(ebookings);
    ctx["announcements"] = json!(ann_res.unwrap_or_default());
    ctx["logs"] = json!(logs_res.unwrap_or_default());
    ctx["feedbacks"] = json!(fb_res.unwrap_or_default());
    ctx["reports"] = json!(rep_res.unwrap_or_default());
    ctx["demo_logs"] = json!(demo_res.unwrap_or_default());
    Ok(
        render_page_for_session(state, jar, Some(&sess), template, ctx)
            .await?
            .into_response(),
    )
}

pub async fn manage_rooms(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageRooms", "manageRoom.html").await
}
pub async fn manage_rbookings(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageRBookings", "manageRBooking.html").await
}
pub async fn manage_ebookings(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageEBookings", "manageEBooking.html").await
}
pub async fn manage_announcements(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageAnnouncements", "manageAnnounce.html").await
}
pub async fn manage_faces(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageFaces", "manageFaces.html").await
}
pub async fn view_access_logs(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ViewRoomAccessLog", "AccessLogView.html").await
}
pub async fn manage_reports(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageReport", "ManageReport.html").await
}
pub async fn view_feedback(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ViewFeedback", "ViewFeedback.html").await
}
pub async fn manage_demo_logs(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/ManageDemoLogs", "ManageDemoLogs.html").await
}
pub async fn admin_add_rbook_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/adminAddRBook", "adminAddRBook.html").await
}
pub async fn admin_add_ebook_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    admin_page_with_data(&s, &jar, "/adminAddEBook", "adminAddEBook.html").await
}
pub async fn register_face_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render_page_for_session(
        &s,
        &jar,
        Some(&sess),
        "faceRegister.html",
        base_ctx("/register_face", Some(&sess.user)),
    )
    .await?
    .into_response())
}
pub async fn rooms_discovery(
    State(s): State<AppState>,
    jar: CookieJar,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    let room_type_filter = params.get("type").map(|v| v.as_str()).unwrap_or("");
    let query_filter = params
        .get("q")
        .map(|v| v.trim().to_lowercase())
        .unwrap_or_default();
    let mut rooms = list_rooms_with_status(&s.db, None, now_myt())
        .await
        .unwrap_or_default();
    if room_type_filter == "r" {
        rooms.retain(|r| r.room_type.as_deref() == Some("Normal Room"));
    } else if room_type_filter == "e" {
        rooms.retain(|r| r.room_type.as_deref() != Some("Normal Room"));
    }
    if !query_filter.is_empty() {
        rooms.retain(|r| r.room_name.to_lowercase().contains(&query_filter));
    }
    let mut ctx = base_ctx("/rooms/discovery", sess.as_ref().map(|x| &x.user));
    ctx["rooms"] = json!(rooms);
    Ok(render_page_for_session(
        &s,
        &jar,
        sess.as_ref(),
        "partials/_room_discovery_list.html",
        ctx,
    )
    .await?
    .into_response())
}
pub async fn announcements_feed(
    State(s): State<AppState>,
    jar: CookieJar,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    let search = params
        .get("search")
        .map(|v| v.trim().to_lowercase())
        .unwrap_or_default();
    let mut announcements = list_announcements(&s.db).await.unwrap_or_default();
    if !search.is_empty() {
        announcements.retain(|a| {
            a.title.to_lowercase().contains(&search) || a.content.to_lowercase().contains(&search)
        });
    }
    let mut ctx = base_ctx("/announcements/feed", sess.as_ref().map(|x| &x.user));
    ctx["announcements"] = json!(announcements);
    Ok(render_page_for_session(
        &s,
        &jar,
        sess.as_ref(),
        "partials/_announcement_list.html",
        ctx,
    )
    .await?
    .into_response())
}
pub async fn announcement_view(
    State(s): State<AppState>,
    jar: CookieJar,
    axum::extract::Path(id): axum::extract::Path<i32>,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    let announcements = list_announcements(&s.db).await.unwrap_or_default();
    let Some(ann) = announcements.into_iter().find(|a| a.announce_id == id) else {
        return Err(AppError::NotFound("Announcement not found".into()));
    };
    let mut ctx = base_ctx("/announcements/view", sess.as_ref().map(|x| &x.user));
    ctx["announcement"] = json!(ann);
    Ok(render_page_for_session(
        &s,
        &jar,
        sess.as_ref(),
        "partials/_announcement_modal_content.html",
        ctx,
    )
    .await?
    .into_response())
}
pub async fn filter_bookings(
    State(s): State<AppState>,
    jar: CookieJar,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    let kind = params.get("type").map(|v| v.as_str()).unwrap_or("room");
    let status_filter = params
        .get("status")
        .map(|v| v.trim().to_lowercase())
        .unwrap_or_default();
    let mut rbookings = list_room_bookings(&s.db, &sess.user)
        .await
        .unwrap_or_default();
    let mut ebookings = list_event_bookings(&s.db, &sess.user)
        .await
        .unwrap_or_default();
    if !status_filter.is_empty() && status_filter != "all" {
        rbookings.retain(|b| format!("{:?}", b.rbook_status).to_lowercase() == status_filter);
        ebookings.retain(|b| format!("{:?}", b.ebook_status).to_lowercase() == status_filter);
    }
    let mut ctx = base_ctx("/filter-bookings", Some(&sess.user));
    ctx["rbookings"] = json!(rbookings);
    ctx["ebookings"] = json!(ebookings);
    ctx["room_bookings"] = json!(rbookings);
    ctx["event_bookings"] = json!(ebookings);
    let tpl = if kind == "event" {
        "partials/_event_bookings_table.html"
    } else {
        "partials/_room_bookings_table.html"
    };
    Ok(render_page_for_session(&s, &jar, Some(&sess), tpl, ctx)
        .await?
        .into_response())
}
pub async fn toast_partial(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    let ctx = base_ctx("/toast-partial", sess.as_ref().map(|x| &x.user));
    Ok(
        render_page_for_session(&s, &jar, sess.as_ref(), "partials/_toast.html", ctx)
            .await
            .unwrap_or_else(|_| Html(String::new()))
            .into_response(),
    )
}
pub async fn demo_page(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    Ok(render_page_for_session(
        &s,
        &jar,
        sess.as_ref(),
        "demo.html",
        base_ctx("/demo", sess.as_ref().map(|x| &x.user)),
    )
    .await?
    .into_response())
}
pub async fn profile_page(State(s): State<AppState>, jar: CookieJar) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render_page_for_session(
        &s,
        &jar,
        Some(&sess),
        "profile.html",
        base_ctx("/profile", Some(&sess.user)),
    )
    .await?
    .into_response())
}
pub async fn feedback_page(
    State(s): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(sess) = load_web_session(&s, &jar).await? else {
        return Ok(Redirect::to("/login").into_response());
    };
    Ok(render_page_for_session(
        &s,
        &jar,
        Some(&sess),
        "Feedback.html",
        base_ctx("/feedback", Some(&sess.user)),
    )
    .await?
    .into_response())
}
pub async fn checkin_qr_page(
    State(s): State<AppState>,
    jar: CookieJar,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let sess = load_web_session(&s, &jar).await.ok().flatten();
    let mut ctx = base_ctx("/checkin/qr", sess.as_ref().map(|x| &x.user));
    if let Some(token) = params
        .get("token")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        let Some(active) = sess.as_ref() else {
            return Ok(Redirect::to("/login").into_response());
        };
        let booking_id = params
            .get("booking_id")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        let booking_type = match params
            .get("booking_type")
            .map(|v| v.to_lowercase())
            .as_deref()
        {
            Some("event") => BookingType::Event,
            _ => BookingType::Room,
        };
        if booking_id <= 0 {
            ctx["success"] = json!(false);
            ctx["message"] = json!("Invalid QR check-in link (missing booking ID).");
        } else {
            match redeem_qr_token(
                &s.db,
                booking_type,
                booking_id,
                token,
                Some(&active.user.user_id),
                now_myt(),
            )
            .await
            {
                Ok(res) => {
                    let _ = set_door_unlock_pulse(
                        &s.valkey,
                        res.room_id,
                        "qr_redeemed",
                        Some(res.booking_id),
                        res.actor_id.clone(),
                    )
                    .await;
                    ctx["success"] = json!(true);
                    ctx["message"] = json!(format!(
                        "Checked in to Room #{} for booking #{}.",
                        res.room_id, res.booking_id
                    ));
                }
                Err(err) => {
                    ctx["success"] = json!(false);
                    ctx["message"] = json!(err.to_string());
                }
            }
        }
    }
    Ok(
        render_page_for_session(&s, &jar, sess.as_ref(), "checkin_qr.html", ctx)
            .await?
            .into_response(),
    )
}
pub async fn ui_pulse() -> Json<Value> {
    Json(json!({ "status": "ok", "timestamp": now_myt().to_string() }))
}
