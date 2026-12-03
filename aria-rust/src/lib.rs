pub mod config;
pub mod domain;
pub mod error;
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
        .route("/api/rooms", get(routes::rooms::list_rooms))
        .route("/api/rooms/{id}", get(routes::rooms::get_room))
        .route("/api/bookings", post(routes::bookings::create_booking))
        .with_state(state)
}
