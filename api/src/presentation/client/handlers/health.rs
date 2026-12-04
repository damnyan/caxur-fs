use crate::infrastructure::db::DbPool;
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde_json::json;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Health check endpoint with database connectivity test conforming to the IETF Draft standard
#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = 200, description = "Service health check passed", body = serde_json::Value),
        (status = 503, description = "Service health check failed", body = serde_json::Value)
    ),
    tag = "Health"
)]
pub async fn health_check(State(pool): State<DbPool>) -> impl IntoResponse {
    let now = OffsetDateTime::now_utc();
    let time_str = now.format(&Rfc3339).unwrap_or_else(|_| now.to_string());

    // Test database connectivity
    let db_check = async {
        let mut lease = pool.acquire().await?;
        sqlx::query("SELECT 1").fetch_one(lease.as_mut()?).await?;
        lease.mark_clean();
        Ok::<(), sqlx::Error>(())
    }
    .await;

    match db_check {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({
                "status": "pass",
                "version": VERSION,
                "checks": {
                    "database:postgres": [
                        {
                            "componentType": "datastore",
                            "status": "pass",
                            "time": time_str
                        }
                    ]
                }
            })),
        ),
        Err(e) => {
            tracing::error!("Database health check failed: {:?}", e);
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "fail",
                    "version": VERSION,
                    "checks": {
                        "database:postgres": [
                            {
                                "componentType": "datastore",
                                "status": "fail",
                                "output": "Database connectivity check failed"
                            }
                        ]
                    }
                })),
            )
        }
    }
}
