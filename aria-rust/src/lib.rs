pub mod config;
pub mod domain;
pub mod error;
pub mod middleware;
pub mod routes;
pub mod state;

use axum::{
    Router,
    routing::{get, post},
};

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health/live", get(routes::health::live))
        .route("/health/ready", get(routes::health::ready))
        .route("/api/auth/login", post(routes::auth::login))
        .route("/api/auth/logout", post(routes::auth::logout))
        .route("/api/auth/me", get(routes::auth::me))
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
            axum::routing::patch(routes::bookings::update_booking)
                .delete(routes::bookings::delete_booking),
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
            axum::routing::patch(routes::bookings::update_event)
                .delete(routes::bookings::delete_event),
        )
        .route(
            "/api/event-bookings/{id}/cancel",
            post(routes::bookings::cancel_event),
        )
        .route("/api/qr/issue", post(routes::qr::issue))
        .route("/api/qr/redeem", post(routes::qr::redeem))
        .route(
            "/api/accesslogs",
            get(routes::access_logs::list_logs).post(routes::access_logs::create_log),
        )
        .route(
            "/api/announcements",
            get(routes::supporting::get_announcements).post(routes::supporting::post_announcement),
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
            "/api/demo-visits",
            get(routes::supporting::get_demo_visits).post(routes::supporting::post_demo_visit),
        )
        .with_state(state)
}
