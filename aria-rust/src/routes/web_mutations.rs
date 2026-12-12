use std::collections::HashMap;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
};
use axum_extra::extract::CookieJar;
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use chrono::{NaiveDate, NaiveDateTime};
use redis::AsyncCommands;

use crate::{
    domain::{
        auth::{RegisterUserInput, UserRole, register_user},
        booking::{
            CreateEventBookingInput, CreateRoomBookingInput, cancel_event_booking,
            cancel_room_booking, create_event_booking, create_room_booking, delete_event_booking,
            delete_room_booking,
        },
        room::{
            CreateRoomInput, RoomStatus, UpdateRoomInput, create_room, delete_room, update_room,
        },
        supporting::{
            CreateAnnouncementInput, CreateFeedbackInput, CreateReportInput, clear_demo_visit_logs,
            create_announcement, create_feedback, create_report, delete_access_log,
            delete_demo_visit_log, delete_report,
        },
    },
    error::AppError,
    middleware::web_session::{WebSessionRecord, load_web_session, push_flash, verify_csrf_token},
    state::AppState,
};

fn decode_form_component(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(val) = u8::from_str_radix(hex, 16)
                {
                    out.push(val);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse either `application/x-www-form-urlencoded` or `multipart/form-data` without extra crates.
fn parse_form_or_multipart(
    headers: &HeaderMap,
    body: &Bytes,
) -> (HashMap<String, String>, Option<Vec<u8>>) {
    let ct = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Some(boundary) = ct
        .split(';')
        .find_map(|p| p.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"'))
    {
        let mut fields = HashMap::new();
        let mut file_bytes: Option<Vec<u8>> = None;
        let delim = format!("--{boundary}");
        let delim_bytes = delim.as_bytes();
        let mut pos = 0;
        while let Some(rel) = body[pos..]
            .windows(delim_bytes.len())
            .position(|w| w == delim_bytes)
        {
            let start = pos + rel + delim_bytes.len();
            if body[start..].starts_with(b"--") {
                break;
            }
            let part_start = if body[start..].starts_with(b"\r\n") {
                start + 2
            } else {
                start
            };
            let next_rel = body[part_start..]
                .windows(delim_bytes.len())
                .position(|w| w == delim_bytes)
                .unwrap_or(body.len() - part_start);
            let mut part = &body[part_start..part_start + next_rel];
            if part.ends_with(b"\r\n") {
                part = &part[..part.len() - 2];
            }
            if let Some(hdr_end) = part.windows(4).position(|w| w == b"\r\n\r\n") {
                let hdr_str = String::from_utf8_lossy(&part[..hdr_end]);
                let val = &part[hdr_end + 4..];
                if let Some(name) = hdr_str
                    .split("name=\"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                {
                    if hdr_str.contains("filename=\"") {
                        if !val.is_empty() {
                            file_bytes = Some(val.to_vec());
                        }
                    } else {
                        fields.insert(
                            name.to_string(),
                            String::from_utf8_lossy(val).trim().to_string(),
                        );
                    }
                }
            }
            pos = part_start + next_rel;
        }
        return (fields, file_bytes);
    }

    let mut fields = HashMap::new();
    for pair in String::from_utf8_lossy(body).split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            fields.insert(decode_form_component(k), decode_form_component(v));
        }
    }
    (fields, None)
}

async fn require_session_csrf(
    state: &AppState,
    jar: &CookieJar,
    headers: &HeaderMap,
    fields: &HashMap<String, String>,
) -> Result<WebSessionRecord, AppError> {
    let sess = load_web_session(state, jar)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Login required".to_string()))?;
    let candidate = headers
        .get("x-csrftoken")
        .or_else(|| headers.get("x-csrf-token"))
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fields.get("csrf_token").map(String::as_str))
        .unwrap_or("");
    verify_csrf_token(&sess, candidate)?;
    Ok(sess)
}

async fn require_admin_csrf(
    state: &AppState,
    jar: &CookieJar,
    headers: &HeaderMap,
    fields: &HashMap<String, String>,
) -> Result<WebSessionRecord, AppError> {
    let sess = require_session_csrf(state, jar, headers, fields).await?;
    if sess.user.role != UserRole::Admin {
        return Err(AppError::Forbidden("Admin role required".to_string()));
    }
    Ok(sess)
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn parse_iso_local_datetime(s: &str) -> Result<NaiveDateTime, AppError> {
    let trimmed = s.trim();
    NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M"))
        .map_err(|_| AppError::Validation("Invalid date/time format".to_string()))
}

fn parse_date_time(date: &str, time: &str) -> Result<NaiveDateTime, AppError> {
    let combined = format!("{} {}", date.trim(), time.trim());
    NaiveDateTime::parse_from_str(&combined, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(&combined, "%Y-%m-%d %H:%M"))
        .map_err(|_| AppError::Validation("Invalid date/time format".to_string()))
}

fn parse_room_status(s: &str) -> Option<RoomStatus> {
    match s.trim() {
        "Available" => Some(RoomStatus::Available),
        "Occupied" => Some(RoomStatus::Occupied),
        "Maintenance" => Some(RoomStatus::Maintenance),
        _ => None,
    }
}

pub async fn stud_register_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let p1 = f.get("StudPassword1").cloned().unwrap_or_default();
    let p2 = f.get("StudPassword2").cloned().unwrap_or_default();
    if p1 != p2 || p1.len() < 6 {
        let _ = push_flash(
            &state,
            &jar,
            "error",
            "Passwords must match and be at least 6 characters.",
        )
        .await;
        return Ok(Redirect::to("/studRegister").into_response());
    }
    let input = RegisterUserInput {
        role: UserRole::Student,
        user_id: f.get("StudID").cloned().unwrap_or_default(),
        name: f.get("StudName").cloned().unwrap_or_default(),
        email: f.get("StudEmail").cloned().unwrap_or_default(),
        contact_num: f.get("StudContactNum").cloned().unwrap_or_default(),
        password: p1,
    };
    match register_user(&state.db, input).await {
        Ok(_) => {
            let _ = push_flash(
                &state,
                &jar,
                "success",
                "Registration submitted. Awaiting admin approval.",
            )
            .await;
            Ok(Redirect::to("/login").into_response())
        }
        Err(err) => {
            let _ = push_flash(&state, &jar, "error", &err.to_string()).await;
            Ok(Redirect::to("/studRegister").into_response())
        }
    }
}

pub async fn staff_register_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let p1 = f.get("StaffPassword1").cloned().unwrap_or_default();
    let p2 = f.get("StaffPassword2").cloned().unwrap_or_default();
    if p1 != p2 || p1.len() < 6 {
        let _ = push_flash(
            &state,
            &jar,
            "error",
            "Passwords must match and be at least 6 characters.",
        )
        .await;
        return Ok(Redirect::to("/staffRegister").into_response());
    }
    let input = RegisterUserInput {
        role: UserRole::Staff,
        user_id: f.get("StaffID").cloned().unwrap_or_default(),
        name: f.get("StaffName").cloned().unwrap_or_default(),
        email: f.get("StaffEmail").cloned().unwrap_or_default(),
        contact_num: f.get("StaffContactNum").cloned().unwrap_or_default(),
        password: p1,
    };
    match register_user(&state.db, input).await {
        Ok(_) => {
            let _ = push_flash(
                &state,
                &jar,
                "success",
                "Staff registration submitted. Awaiting admin approval.",
            )
            .await;
            Ok(Redirect::to("/login").into_response())
        }
        Err(err) => {
            let _ = push_flash(&state, &jar, "error", &err.to_string()).await;
            Ok(Redirect::to("/staffRegister").into_response())
        }
    }
}

pub async fn add_rbook_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    let is_htmx = headers.contains_key("hx-request");
    let fallback_redirect = match sess.user.role {
        UserRole::Student => "/homeStud",
        UserRole::Staff => "/homeStaff",
        UserRole::Admin => "/homeAdmin",
    };

    let room_id: i32 = f
        .get("roomSelect")
        .or_else(|| f.get("RoomID"))
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| AppError::Validation("Invalid room".to_string()))?;
    let start = if let Some(iso) = f.get("Start").filter(|s| !s.trim().is_empty()) {
        parse_iso_local_datetime(iso)?
    } else {
        parse_date_time(
            f.get("rbookstart").map(String::as_str).unwrap_or(""),
            f.get("rbooktimeStart").map(String::as_str).unwrap_or(""),
        )?
    };
    let end = if let Some(iso) = f.get("End").filter(|s| !s.trim().is_empty()) {
        parse_iso_local_datetime(iso)?
    } else {
        parse_date_time(
            f.get("rbookend").map(String::as_str).unwrap_or(""),
            f.get("rbooktimeEnd").map(String::as_str).unwrap_or(""),
        )?
    };
    let (stud_id, staff_id) = match sess.user.role {
        UserRole::Student => (Some(sess.user.user_id.clone()), None),
        UserRole::Staff => (None, Some(sess.user.user_id.clone())),
        UserRole::Admin => (None, None),
    };
    let input = CreateRoomBookingInput {
        room_id,
        stud_id,
        staff_id,
        start,
        end,
        purpose: f.get("Purpose").cloned().unwrap_or_default(),
        checkin_method: f.get("checkinMethod").cloned(),
    };
    match create_room_booking(&state.db, input).await {
        Ok(b) => {
            if !is_htmx {
                let _ = push_flash(
                    &state,
                    &jar,
                    "success",
                    &format!("Room booking #{} created.", b.rbook_id),
                )
                .await;
                return Ok(Redirect::to(fallback_redirect).into_response());
            }
            Ok((
                StatusCode::OK,
                [(
                    axum::http::header::HeaderName::from_static("hx-refresh"),
                    "true",
                )],
                Html(format!(
                    "<div class=\"p-3 rounded-lg bg-emerald-50 text-emerald-700 text-sm\">Room booking #{} created.</div>",
                    b.rbook_id
                )),
            )
                .into_response())
        }
        Err(err) => {
            if !is_htmx {
                let _ = push_flash(&state, &jar, "error", &err.to_string()).await;
                return Ok(Redirect::to(fallback_redirect).into_response());
            }
            Ok((
                StatusCode::OK,
                Html(format!(
                    "<div class=\"p-3 rounded-lg bg-red-50 text-red-700 text-sm\">{}</div>",
                    escape_html(&err.to_string())
                )),
            )
                .into_response())
        }
    }
}

pub async fn add_ebook_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    let room_id: i32 = f
        .get("eroomSelect")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| AppError::Validation("Invalid room".to_string()))?;
    let start = parse_date_time(
        f.get("ebookstart").map(String::as_str).unwrap_or(""),
        f.get("ebooktimeStart").map(String::as_str).unwrap_or(""),
    )?;
    let end = parse_date_time(
        f.get("ebookend").map(String::as_str).unwrap_or(""),
        f.get("ebooktimeEnd").map(String::as_str).unwrap_or(""),
    )?;
    let (stud_id, staff_id) = match sess.user.role {
        UserRole::Student => (Some(sess.user.user_id.clone()), None),
        UserRole::Staff => (None, Some(sess.user.user_id.clone())),
        UserRole::Admin => (None, None),
    };
    let input = CreateEventBookingInput {
        room_id,
        stud_id,
        staff_id,
        start,
        end,
        purpose: f.get("Purpose").cloned().unwrap_or_default(),
        add_detail: f.get("addDetail").cloned(),
        checkin_method: f.get("checkinMethod").cloned(),
    };
    match create_event_booking(&state.db, input).await {
        Ok(b) => Ok((
            StatusCode::OK,
            [(axum::http::header::HeaderName::from_static("hx-refresh"), "true")],
            Html(format!(
                "<div class=\"p-3 rounded-lg bg-emerald-50 text-emerald-700 text-sm\">Event booking #{} created.</div>",
                b.ebook_id
            )),
        )
            .into_response()),
        Err(err) => Ok((
            StatusCode::OK,
            Html(format!(
                "<div class=\"p-3 rounded-lg bg-red-50 text-red-700 text-sm\">{}</div>",
                escape_html(&err.to_string())
            )),
        )
            .into_response()),
    }
}

pub async fn cancel_room_booking_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(booking_id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    cancel_room_booking(&state.db, booking_id, &sess.user).await?;
    Ok((
        StatusCode::OK,
        [(
            axum::http::header::HeaderName::from_static("hx-refresh"),
            "true",
        )],
        Html("<span class=\"text-xs text-slate-500\">Cancelled</span>".to_string()),
    )
        .into_response())
}

pub async fn cancel_event_booking_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(booking_id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    cancel_event_booking(&state.db, booking_id, &sess.user).await?;
    Ok((
        StatusCode::OK,
        [(
            axum::http::header::HeaderName::from_static("hx-refresh"),
            "true",
        )],
        Html("<span class=\"text-xs text-slate-500\">Cancelled</span>".to_string()),
    )
        .into_response())
}

pub async fn feedback_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    let subject = f
        .get("feedbackType")
        .cloned()
        .unwrap_or_else(|| "General".to_string());
    let content = f.get("FeedbackContent").cloned().unwrap_or_default();
    create_feedback(
        &state.db,
        &sess.user,
        CreateFeedbackInput { subject, content },
    )
    .await?;
    let _ = push_flash(&state, &jar, "success", "Feedback submitted. Thank you!").await;
    Ok(Redirect::to("/feedback").into_response())
}

pub async fn manage_rooms_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    create_room(
        &state.db,
        &sess.user.user_id,
        CreateRoomInput {
            room_name: f.get("roomName").cloned().unwrap_or_default(),
            room_info: f.get("roomInfo").cloned(),
            room_type: f.get("roomType").cloned(),
            room_status: f.get("roomStatus").and_then(|s| parse_room_status(s)),
            room_img: None,
        },
    )
    .await?;
    let _ = push_flash(&state, &jar, "success", "Room created.").await;
    Ok(Redirect::to("/ManageRooms").into_response())
}

pub async fn update_room_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    let room_id: i32 = f
        .get("roomID")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| AppError::Validation("Invalid roomID".to_string()))?;
    update_room(
        &state.db,
        room_id,
        UpdateRoomInput {
            room_name: f.get("roomName").cloned(),
            room_info: f.get("roomInfo").cloned(),
            room_type: f.get("roomType").cloned(),
            room_status: f.get("roomStatus").and_then(|s| parse_room_status(s)),
            room_img: None,
        },
    )
    .await?;
    let _ = push_flash(&state, &jar, "success", "Room updated.").await;
    Ok(Redirect::to("/ManageRooms").into_response())
}

pub async fn delete_room_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(room_id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_room(&state.db, room_id).await?;
    let _ = push_flash(&state, &jar, "success", "Room deleted.").await;
    Ok(Redirect::to("/ManageRooms").into_response())
}

pub async fn delete_rbook_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_room_booking(&state.db, id).await?;
    let _ = push_flash(&state, &jar, "success", "Room booking deleted.").await;
    Ok(Redirect::to("/ManageRBookings").into_response())
}

pub async fn delete_ebook_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_event_booking(&state.db, id).await?;
    let _ = push_flash(&state, &jar, "success", "Event booking deleted.").await;
    Ok(Redirect::to("/ManageEBookings").into_response())
}

pub async fn manage_announcements_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    create_announcement(
        &state.db,
        &sess.user.user_id,
        CreateAnnouncementInput {
            title: f.get("ATitle").cloned().unwrap_or_default(),
            content: f.get("AContent").cloned().unwrap_or_default(),
        },
    )
    .await?;
    let _ = push_flash(&state, &jar, "success", "Announcement posted.").await;
    if headers.contains_key("hx-request") {
        return Ok((
            StatusCode::OK,
            [(
                axum::http::header::HeaderName::from_static("hx-refresh"),
                "true",
            )],
            Html("<div class=\"text-sm text-emerald-700\">Announcement posted.</div>".to_string()),
        )
            .into_response());
    }
    Ok(Redirect::to("/ManageAnnouncements").into_response())
}

pub async fn delete_access_log_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_access_log(&state.db, id).await?;
    let _ = push_flash(&state, &jar, "success", "Access log deleted.").await;
    Ok(Redirect::to("/ViewRoomAccessLog").into_response())
}

pub async fn get_report_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    let month_str = f.get("reportmonth").cloned().unwrap_or_default();
    let month_year = NaiveDate::parse_from_str(&format!("{month_str}-01"), "%Y-%m-%d").ok();
    create_report(
        &state.db,
        CreateReportInput {
            report_title: Some(format!("Monthly Usage Report ({month_str})")),
            room_id: None,
            total_num_bookings: Some(0),
            total_hours_booked: Some(0.0),
            month_year,
            stud_id: None,
            staff_id: None,
            subject: Some(format!("Report {month_str}")),
            content: Some("Generated via ARIA Rust".to_string()),
        },
    )
    .await?;
    let _ = push_flash(&state, &jar, "success", "Report generated.").await;
    Ok(Redirect::to("/ManageReport").into_response())
}

pub async fn delete_report_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_report(&state.db, id).await?;
    let _ = push_flash(&state, &jar, "success", "Report deleted.").await;
    Ok(Redirect::to("/ManageReport").into_response())
}

pub async fn clear_demo_logs_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    clear_demo_visit_logs(&state.db).await?;
    let _ = push_flash(&state, &jar, "success", "Demo logs cleared.").await;
    Ok(Redirect::to("/ManageDemoLogs").into_response())
}

pub async fn delete_demo_log_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    delete_demo_visit_log(&state.db, id).await?;
    let _ = push_flash(&state, &jar, "success", "Demo log deleted.").await;
    Ok(Redirect::to("/ManageDemoLogs").into_response())
}

async fn record_registered_face(
    db: &sqlx::PgPool,
    user: &crate::domain::auth::AuthenticatedUser,
) {
    let (stud_id, staff_id) = match user.role {
        UserRole::Student => (Some(user.user_id.as_str()), None),
        UserRole::Staff => (None, Some(user.user_id.as_str())),
        UserRole::Admin => return,
    };
    let exists: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM registeredfaces WHERE "StudID" = $1 OR "StaffID" = $1)"#,
    )
    .bind(&user.user_id)
    .fetch_one(db)
    .await
    .unwrap_or(false);
    if !exists {
        let _ = sqlx::query(
            r#"INSERT INTO registeredfaces ("FaceIMG", "StudID", "StaffID") VALUES ('ml_enrolled', $1, $2)"#,
        )
        .bind(stud_id)
        .bind(staff_id)
        .execute(db)
        .await;
    }
}

pub async fn register_face_upload_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, file_bytes) = parse_form_or_multipart(&headers, &body);
    let sess = require_session_csrf(&state, &jar, &headers, &f).await?;
    let Some(bytes) = file_bytes else {
        let _ = push_flash(
            &state,
            &jar,
            "error",
            "Please select a face image to upload.",
        )
        .await;
        return Ok(Redirect::to("/register_face").into_response());
    };
    let url = format!(
        "{}/ml/embed",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let mut req = state
        .http_client
        .post(&url)
        .json(&serde_json::json!({ "image_b64": B64.encode(&bytes) }));
    if !state.config.ml_internal_token.is_empty() {
        req = req.bearer_auth(&state.config.ml_internal_token);
    }
    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            record_registered_face(&state.db, &sess.user).await;
            let _ = push_flash(
                &state,
                &jar,
                "success",
                "Face image processed successfully.",
            )
            .await;
        }
        _ => {
            let _ = push_flash(
                &state,
                &jar,
                "error",
                "Face ML service unavailable or no face detected.",
            )
            .await;
        }
    }
    Ok(Redirect::to("/register_face").into_response())
}

pub async fn process_scanner_frame_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    const TRAIN_LIMIT: i64 = 9;
    const MAX_FRAME_BYTES: usize = 5 * 1024 * 1024;

    let empty_fields = HashMap::new();
    let sess = require_session_csrf(&state, &jar, &headers, &empty_fields).await?;

    let payload: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "status": "error",
                    "message": "Invalid JSON payload"
                })),
            )
                .into_response());
        }
    };

    let Some(raw_image) = payload.get("image").and_then(|v| v.as_str()) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "status": "error",
                "message": "No image data"
            })),
        )
            .into_response());
    };

    let b64_part = raw_image
        .split_once(',')
        .map(|(_, rest)| rest)
        .unwrap_or(raw_image)
        .trim();
    let Ok(image_bytes) = B64.decode(b64_part) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "status": "error",
                "message": "Invalid base64 image data"
            })),
        )
            .into_response());
    };
    if image_bytes.is_empty() || image_bytes.len() > MAX_FRAME_BYTES {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "status": "error",
                "message": "Image frame is empty or exceeds 5 MiB limit"
            })),
        )
            .into_response());
    }

    let url = format!(
        "{}/ml/embed",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let mut req = state
        .http_client
        .post(&url)
        .json(&serde_json::json!({ "image_b64": B64.encode(&image_bytes) }));
    if !state.config.ml_internal_token.is_empty() {
        req = req.bearer_auth(&state.config.ml_internal_token);
    }

    let count_key = format!(
        "aria:face_reg_count:{}:{}",
        sess.user.role.as_str(),
        sess.user.user_id
    );

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let mut count: i64 = 1;
            if let Ok(mut conn) = state.valkey.get_multiplexed_async_connection().await {
                if let Ok(next_count) = conn.incr::<_, _, i64>(&count_key, 1).await {
                    count = next_count;
                    let _: redis::RedisResult<bool> = conn.expire(&count_key, 600).await;
                }
                if count >= TRAIN_LIMIT {
                    let _: redis::RedisResult<i64> = conn.del(&count_key).await;
                }
            }

            if count >= TRAIN_LIMIT {
                record_registered_face(&state.db, &sess.user).await;
                let redirect_to = match sess.user.role {
                    UserRole::Student => "/homeStud",
                    UserRole::Staff => "/homeStaff",
                    UserRole::Admin => "/homeAdmin",
                };
                return Ok((
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "status": "success",
                        "message": "Face Registered!",
                        "count": count,
                        "limit": TRAIN_LIMIT,
                        "redirect": redirect_to
                    })),
                )
                    .into_response());
            }

            Ok((
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "processing",
                    "message": format!("Capturing... {count}/{TRAIN_LIMIT}"),
                    "count": count,
                    "limit": TRAIN_LIMIT
                })),
            )
                .into_response())
        }
        Ok(resp) if resp.status().is_client_error() => {
            let current: i64 =
                if let Ok(mut conn) = state.valkey.get_multiplexed_async_connection().await {
                    conn.get(&count_key).await.unwrap_or(0)
                } else {
                    0
                };
            Ok((
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "searching",
                    "message": "No face detected",
                    "count": current,
                    "limit": TRAIN_LIMIT
                })),
            )
                .into_response())
        }
        _ => Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "status": "error",
                "message": "Face ML service unavailable. Please use photo upload fallback."
            })),
        )
            .into_response()),
    }
}

pub async fn train_data_post(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (f, _) = parse_form_or_multipart(&headers, &body);
    let _sess = require_admin_csrf(&state, &jar, &headers, &f).await?;
    let url = format!(
        "{}/ml/train",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let mut req = state.http_client.post(&url).json(&serde_json::json!({}));
    if !state.config.ml_internal_token.is_empty() {
        req = req.bearer_auth(&state.config.ml_internal_token);
    }
    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let _ = push_flash(&state, &jar, "success", "Face model training completed.").await;
        }
        _ => {
            let _ = push_flash(
                &state,
                &jar,
                "error",
                "Face model training failed or ML service unavailable.",
            )
            .await;
        }
    }
    Ok(Redirect::to("/ManageFaces").into_response())
}
