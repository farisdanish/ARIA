pub mod config;
pub mod domain;
pub mod error;
pub mod jobs;
pub mod middleware;
pub mod observability;
pub mod routes;
pub mod state;
pub mod templates;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware as axum_mw,
    routing::{get, patch, post},
};
use tower_http::services::ServeDir;

use crate::state::AppState;

const MAX_FRAME_PAYLOAD_BYTES: usize = 5 * 1024 * 1024;

pub fn build_router(state: AppState) -> Router {
    let static_dir = state.config.static_dir.clone();

    let recognize_route = Router::new()
        .route(
            "/api/recognize_frame",
            post(routes::device::recognize_frame),
        )
        .route("/demo/register-frame", post(routes::demo::register_frame))
        .route("/demo/recognize", post(routes::demo::recognize))
        .layer(DefaultBodyLimit::max(MAX_FRAME_PAYLOAD_BYTES));

    Router::new()
        .route("/health/live", get(routes::health::live))
        .route("/health/ready", get(routes::health::ready))
        .route("/metrics", get(observability::metrics_handler))
        .route("/api/auth/login", post(routes::auth::login))
        .route("/api/auth/logout", post(routes::auth::logout))
        .route("/api/auth/me", get(routes::auth::me))
        .route("/api/auth/register", post(routes::auth::register))
        .route("/api/auth/check-id", get(routes::auth::check_id))
        .route(
            "/api/admin/users/{role}/{user_id}/status",
            patch(routes::admin_api::update_user_status),
        )
        .route(
            "/api/rooms",
            get(routes::rooms::list_rooms).post(routes::rooms::create_room),
        )
        .route(
            "/api/rooms/{id}",
            get(routes::rooms::get_room)
                .patch(routes::rooms::update_room)
                .delete(routes::rooms::delete_room),
        )
        .route(
            "/api/bookings",
            get(routes::bookings::list_bookings).post(routes::bookings::create_booking),
        )
        .route(
            "/api/bookings/{id}",
            patch(routes::bookings::update_booking).delete(routes::bookings::delete_booking),
        )
        .route(
            "/api/bookings/{id}/cancel",
            post(routes::bookings::cancel_booking),
        )
        .route(
            "/api/event-bookings",
            get(routes::bookings::list_events).post(routes::bookings::create_event),
        )
        .route(
            "/api/event-bookings/{id}",
            patch(routes::bookings::update_event).delete(routes::bookings::delete_event),
        )
        .route(
            "/api/event-bookings/{id}/cancel",
            post(routes::bookings::cancel_event),
        )
        .route(
            "/api/calendar/events",
            get(routes::bookings::calendar_events),
        )
        .route(
            "/api/public/calendar/events",
            get(routes::bookings::public_calendar_events),
        )
        .route("/api/qr/issue", post(routes::qr::issue))
        .route("/api/qr/redeem", post(routes::qr::redeem))
        .route(
            "/api/accesslogs",
            get(routes::access_logs::list_logs).post(routes::access_logs::create_log),
        )
        .route(
            "/api/accesslogs/{id}",
            axum::routing::delete(routes::supporting::remove_access_log),
        )
        .route("/api/studentlist", get(routes::admin_api::list_students))
        .route(
            "/api/students/{stud_id}",
            get(routes::admin_api::get_student),
        )
        .route("/api/stafflist", get(routes::admin_api::list_staff))
        .route("/api/staff/{staff_id}", get(routes::admin_api::get_staff))
        .route(
            "/api/RoomBookings/{rbook_id}",
            get(routes::admin_api::get_room_booking),
        )
        .route("/api/roomlist", get(routes::device::get_roomlist))
        .route("/api/rbooklists", get(routes::device::get_rbooklists))
        .route("/api/faces", get(routes::device::get_faces_db))
        .route("/api/facesembeds", get(routes::device::get_faces_embeds))
        .route("/api/faces/train", post(routes::device::train_faces))
        .route(
            "/api/device/access-events",
            post(routes::device::post_device_access_event),
        )
        .route(
            "/api/device/rooms/{room_id}/door-status",
            get(routes::device::get_door_status),
        )
        .merge(recognize_route)
        .route(
            "/api/announcements",
            get(routes::supporting::get_announcements).post(routes::supporting::post_announcement),
        )
        .route(
            "/api/announcements/{id}",
            patch(routes::supporting::patch_announcement)
                .delete(routes::supporting::remove_announcement),
        )
        .route(
            "/api/feedback",
            get(routes::supporting::get_feedback).post(routes::supporting::post_feedback),
        )
        .route(
            "/api/reports",
            get(routes::supporting::get_reports).post(routes::supporting::post_report),
        )
        .route(
            "/api/reports/{id}",
            axum::routing::delete(routes::supporting::remove_report),
        )
        .route(
            "/api/demo-visits",
            get(routes::supporting::get_demo_visits).post(routes::supporting::post_demo_visit),
        )
        .route(
            "/api/demo-visits/clear",
            post(routes::supporting::clear_demo_visits),
        )
        .route(
            "/api/demo-visits/{id}",
            axum::routing::delete(routes::supporting::remove_demo_visit),
        )
        .route("/", get(routes::web::public_home))
        .route(
            "/login",
            get(routes::web::login_get).post(routes::web::login_post),
        )
        .route("/logout", post(routes::web::logout))
        .route("/RegisterSelect", get(routes::web::register_select))
        .route(
            "/studRegister",
            get(routes::web::stud_register_get).post(routes::web_mutations::stud_register_post),
        )
        .route(
            "/staffRegister",
            get(routes::web::staff_register_get).post(routes::web_mutations::staff_register_post),
        )
        .route("/AddRBook", post(routes::web_mutations::add_rbook_post))
        .route("/AddEBook", post(routes::web_mutations::add_ebook_post))
        .route(
            "/cancel-booking/room/{id}",
            post(routes::web_mutations::cancel_room_booking_post),
        )
        .route(
            "/cancel-booking/event/{id}",
            post(routes::web_mutations::cancel_event_booking_post),
        )
        .route("/homeStud", get(routes::web::student_dashboard))
        .route("/homeStaff", get(routes::web::staff_dashboard))
        .route("/homeAdmin", get(routes::web::admin_dashboard))
        .route("/MyBookings", get(routes::web::my_bookings))
        .route(
            "/ManageRooms",
            get(routes::web::manage_rooms).post(routes::web_mutations::manage_rooms_post),
        )
        .route(
            "/updateRoom/",
            post(routes::web_mutations::update_room_post),
        )
        .route("/updateRoom", post(routes::web_mutations::update_room_post))
        .route(
            "/deleteRoom/{id}",
            post(routes::web_mutations::delete_room_post),
        )
        .route("/ManageRBookings", get(routes::web::manage_rbookings))
        .route(
            "/deleteRBook/{id}/",
            post(routes::web_mutations::delete_rbook_post),
        )
        .route(
            "/deleteRBook/{id}",
            post(routes::web_mutations::delete_rbook_post),
        )
        .route("/ManageEBookings", get(routes::web::manage_ebookings))
        .route(
            "/deleteEBook/{id}/",
            post(routes::web_mutations::delete_ebook_post),
        )
        .route(
            "/deleteEBook/{id}",
            post(routes::web_mutations::delete_ebook_post),
        )
        .route(
            "/ManageAnnouncements",
            get(routes::web::manage_announcements)
                .post(routes::web_mutations::manage_announcements_post),
        )
        .route("/ManageFaces", get(routes::web::manage_faces))
        .route("/train_data", post(routes::web_mutations::train_data_post))
        .route(
            "/register_face_upload",
            post(routes::web_mutations::register_face_upload_post),
        )
        .route(
            "/process_scanner_frame",
            post(routes::web_mutations::process_scanner_frame_post),
        )
        .route("/ViewRoomAccessLog", get(routes::web::view_access_logs))
        .route(
            "/deleteRAccessLog/{id}/",
            post(routes::web_mutations::delete_access_log_post),
        )
        .route(
            "/deleteRAccessLog/{id}",
            post(routes::web_mutations::delete_access_log_post),
        )
        .route("/ManageReport", get(routes::web::manage_reports))
        .route("/getReport", post(routes::web_mutations::get_report_post))
        .route(
            "/deleteReport/{id}",
            post(routes::web_mutations::delete_report_post),
        )
        .route("/ViewFeedback", get(routes::web::view_feedback))
        .route("/ManageDemoLogs", get(routes::web::manage_demo_logs))
        .route(
            "/clearDemoLogs",
            post(routes::web_mutations::clear_demo_logs_post),
        )
        .route(
            "/deleteDemoLog/{id}/",
            post(routes::web_mutations::delete_demo_log_post),
        )
        .route(
            "/deleteDemoLog/{id}",
            post(routes::web_mutations::delete_demo_log_post),
        )
        .route("/adminAddRBook", get(routes::web::admin_add_rbook_page))
        .route("/adminAddEBook", get(routes::web::admin_add_ebook_page))
        .route("/register_face", get(routes::web::register_face_page))
        .route("/rooms/discovery", get(routes::web::rooms_discovery))
        .route("/announcements/feed", get(routes::web::announcements_feed))
        .route(
            "/announcements/view/{id}",
            get(routes::web::announcement_view),
        )
        .route("/filter-bookings", get(routes::web::filter_bookings))
        .route("/toast-partial", get(routes::web::toast_partial))
        .route("/demo", get(routes::web::demo_page))
        .route("/demo/session", post(routes::demo::create_session))
        .route("/demo/status", get(routes::demo::session_status))
        .route(
            "/demo/register-complete",
            post(routes::demo::register_complete),
        )
        .route("/demo/reset", post(routes::demo::reset_session))
        .route("/profile", get(routes::web::profile_page))
        .route("/settings", get(routes::web::profile_page))
        .route(
            "/feedback",
            get(routes::web::feedback_page).post(routes::web_mutations::feedback_post),
        )
        .route("/checkin/qr", get(routes::web::checkin_qr_page))
        .route("/api/ui/pulse", get(routes::web::ui_pulse))
        .nest_service("/static", ServeDir::new(static_dir))
        .fallback(|| async { error::AppError::NotFound("route not found".to_string()) })
        .layer(axum_mw::from_fn_with_state(
            state.clone(),
            middleware::rate_limit::enforce_rate_limit,
        ))
        .layer(axum_mw::from_fn(observability::attach_security_headers))
        .layer(axum_mw::from_fn_with_state(
            state.clone(),
            observability::track_http_metrics,
        ))
        .with_state(state)
}
