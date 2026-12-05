use std::path::Path;

use minijinja::{Environment, Value, path_loader, value::Kwargs};
use serde::Serialize;

use crate::error::AppError;

/// Map Flask-style `url_for('blueprint.endpoint', ...)` calls inside `.aria.html` templates to ARIA URLs.
fn url_for(endpoint: &str, kwargs: Kwargs) -> String {
    if endpoint == "static" {
        let filename: String = kwargs.get("filename").unwrap_or_default();
        return format!("/static/{}", filename.trim_start_matches('/'));
    }

    match endpoint {
        "home.home" | "views.home" => "/".to_string(),
        "home.student" | "views.student" => "/homeStud".to_string(),
        "home.staff" | "views.staff" => "/homeStaff".to_string(),
        "home.admin" | "views.admin" => "/homeAdmin".to_string(),
        "auth.login" => "/login".to_string(),
        "auth.logout" => "/logout".to_string(),
        "auth.register_select" => "/RegisterSelect".to_string(),
        "auth.stud_register" => "/studRegister".to_string(),
        "auth.staff_register" => "/staffRegister".to_string(),
        "auth.check_id" => "/api/auth/check-id".to_string(),
        "bookings.my_bookings" => "/MyBookings".to_string(),
        "bookings.add_rbook" => "/AddRBook".to_string(),
        "bookings.add_ebook" => "/AddEBook".to_string(),
        "bookings.update_rbook" => "/updateRBook/".to_string(),
        "bookings.update_ebook" => "/updateEBook/".to_string(),
        "bookings.filter_bookings" => "/filter-bookings".to_string(),
        "bookings.checkin_qr" => "/checkin/qr".to_string(),
        "bookings.manage_rbookings" => "/ManageRBookings".to_string(),
        "bookings.admin_add_rbook" => "/adminAddRBook".to_string(),
        "bookings.manage_ebookings" => "/ManageEBookings".to_string(),
        "bookings.admin_add_ebook" => "/adminAddEBook".to_string(),
        "rooms.manage_rooms" => "/ManageRooms".to_string(),
        "rooms.update_room" => "/updateRoom/".to_string(),
        "rooms.room_discovery" => "/rooms/discovery".to_string(),
        "announcements.manage_announcements" => "/ManageAnnouncements".to_string(),
        "announcements.update_announce" => "/updateAnnounce/".to_string(),
        "announcements.delete_announcement" => "/delete-announcement".to_string(),
        "announcements.announcements_feed" => "/announcements/feed".to_string(),
        "facenet.register_face" => "/register_face".to_string(),
        "facenet.register_face_upload" => "/register_face_upload".to_string(),
        "facenet.train_data" => "/train_data".to_string(),
        "facenet.manage_faces" => "/ManageFaces".to_string(),
        "facenet.face_recog" => "/face_recog".to_string(),
        "home.view_room_access_log" => "/ViewRoomAccessLog".to_string(),
        "home.manage_report" => "/ManageReport".to_string(),
        "home.get_report" => "/getReport".to_string(),
        "home.view_feedback" => "/ViewFeedback".to_string(),
        "home.profile" => "/profile".to_string(),
        "home.settings" => "/settings".to_string(),
        "home.feedback" => "/feedback".to_string(),
        "home.ui_pulse" => "/api/ui/pulse".to_string(),
        "home.toast_partial" => "/toast-partial".to_string(),
        "demo.demo_page" | "demo_bp.demo_page" => "/demo".to_string(),
        "demo.manage_demo_logs" | "demo_bp.manage_demo_logs" => "/ManageDemoLogs".to_string(),
        "demo.clear_demo_logs" | "demo_bp.clear_demo_logs" => "/clearDemoLogs".to_string(),
        other => format!("/{}", other.replace('.', "/")),
    }
}

/// Build a MiniJinja environment pointing at `templates_dir` with per-request CSRF and flash state.
pub fn build_template_env(
    templates_dir: &Path,
    csrf_token_val: String,
    flashes: Vec<(String, String)>,
) -> Environment<'static> {
    let mut env = Environment::new();
    env.set_loader(path_loader(templates_dir));
    env.add_function("url_for", url_for);
    env.add_function("get_flashed_messages", move |kwargs: Kwargs| -> Value {
        let with_categories: bool = kwargs.get("with_categories").unwrap_or(false);
        if with_categories {
            let pairs: Vec<Value> = flashes
                .iter()
                .map(|(cat, msg)| {
                    Value::from(vec![Value::from(cat.as_str()), Value::from(msg.as_str())])
                })
                .collect();
            Value::from(pairs)
        } else {
            let msgs: Vec<Value> = flashes
                .iter()
                .map(|(_, msg)| Value::from(msg.as_str()))
                .collect();
            Value::from(msgs)
        }
    });
    env.add_function("csrf_token", move || -> String { csrf_token_val.clone() });
    env.add_global("aria_ui_enabled", Value::from(true));
    env.add_global("aria_ui_phase", Value::from("all"));
    env
}

/// Render a template by name using `templates_dir`, a serializable context, CSRF token, and flashes.
pub fn render_template_with_request<S: Serialize>(
    templates_dir: &Path,
    name: &str,
    ctx: S,
    csrf_token_val: &str,
    flashes: &[(String, String)],
) -> Result<String, AppError> {
    let env = build_template_env(templates_dir, csrf_token_val.to_string(), flashes.to_vec());
    let tmpl = env
        .get_template(name)
        .map_err(|e| AppError::Internal(format!("template load error ({name}): {e}")))?;
    tmpl.render(ctx)
        .map_err(|e| AppError::Internal(format!("template render error ({name}): {e}")))
}

/// Render a template by name using `templates_dir` and a serializable context.
pub fn render_template<S: Serialize>(
    templates_dir: &Path,
    name: &str,
    ctx: S,
) -> Result<String, AppError> {
    render_template_with_request(templates_dir, name, ctx, "", &[])
}
