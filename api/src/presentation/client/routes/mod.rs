pub mod auth;
pub mod profile;

use crate::infrastructure::state::AppState;
use crate::presentation::client::handlers::profile::get_profile;
use crate::presentation::client::handlers::upload::upload_file;
use crate::presentation::middleware::rate_limit::{api_rate_limit_layer, auth_rate_limit_layer};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};

pub fn routes(state: AppState) -> anyhow::Result<Router<AppState>> {
    let auth_router = Router::new()
        .nest("/auth", auth::routes())
        .layer(auth_rate_limit_layer(
            state.auth_service.clone(),
            state.config.rate_limit_auth_per_minute,
        )?);

    let max_upload_bytes = state.config.max_upload_size_mb.saturating_mul(1024 * 1024);

    let standard_router = Router::new()
        .nest("/profile", profile::routes())
        .nest("/my", Router::new().route("/profile", get(get_profile)))
        .route(
            "/upload",
            post(upload_file).layer(DefaultBodyLimit::max(max_upload_bytes)),
        )
        .layer(api_rate_limit_layer(
            state.auth_service.clone(),
            state.config.rate_limit_per_minute,
        )?);

    Ok(Router::new().merge(auth_router).merge(standard_router))
}
