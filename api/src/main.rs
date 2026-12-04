use anyhow::Context;
use axum::Router;
use caxur::infrastructure;
use caxur::presentation;
use std::env;
use std::future::{self, Future};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let port = env::var("PORT")
        .unwrap_or_else(|_| "3000".to_string())
        .parse::<u16>()
        .unwrap_or(3000);
    run_with_signal(port).await
}

async fn run_with_signal(port: u16) -> anyhow::Result<()> {
    run(port, async {
        let ctrl_c = async {
            if let Err(err) = tokio::signal::ctrl_c().await {
                tracing::error!("Failed to install Ctrl+C handler: {}", err);
            }
        };

        #[cfg(unix)]
        let terminate = async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut signal) => {
                    signal.recv().await;
                }
                Err(err) => {
                    tracing::error!("Failed to install SIGTERM handler: {}", err);
                    future::pending::<()>().await;
                }
            }
        };

        #[cfg(not(unix))]
        let terminate = future::pending::<()>();

        tokio::select! {
            _ = ctrl_c => {},
            _ = terminate => {},
        }
    })
    .await
}

async fn run<F>(port: u16, shutdown_signal: F) -> anyhow::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    dotenvy::dotenv().ok();

    // Initialize tracing only if it hasn't been initialized yet
    // We ignore the error because in tests it might be called multiple times
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            env::var("RUST_LOG").unwrap_or_else(|_| "caxur=debug,tower_http=debug".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .try_init();

    let database_url = env::var("DATABASE_URL").context("DATABASE_URL must be set")?;

    let (listener, app) = bootstrap(&database_url, port).await?;

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal)
    .await?;

    Ok(())
}

async fn bootstrap(database_url: &str, port: u16) -> anyhow::Result<(TcpListener, Router)> {
    let pool = infrastructure::db::create_pool(database_url).await?;

    // Run migrations
    sqlx::migrate!().run(pool.raw()).await?;

    // Get configuration from environment
    let private_key_pem = env::var("JWT_PRIVATE_KEY")
        .context("JWT_PRIVATE_KEY must be set")?
        .replace("\\n", "\n");

    let public_key_pem = env::var("JWT_PUBLIC_KEY")
        .context("JWT_PUBLIC_KEY must be set")?
        .replace("\\n", "\n");
    let access_token_expiry = env::var("JWT_ACCESS_TOKEN_EXPIRY")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(900);
    let refresh_token_expiry = env::var("JWT_REFRESH_TOKEN_EXPIRY")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(604_800);
    let verification_token_expiry = env::var("JWT_VERIFICATION_TOKEN_EXPIRY")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(86_400);

    // Initialize auth service
    let auth_service = Arc::new(
        infrastructure::auth::JwtAuthService::new(
            &private_key_pem,
            &public_key_pem,
            access_token_expiry,
            refresh_token_expiry,
        )
        .map_err(|e| anyhow::anyhow!("Failed to initialize auth service: {}", e))?
        .with_verification_token_expiry(verification_token_expiry),
    );

    let smtp_host = env::var("SMTP_HOST").context("SMTP_HOST must be set")?;
    let smtp_port = env::var("SMTP_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(2525);
    let smtp_username = env::var("SMTP_USERNAME").context("SMTP_USERNAME must be set")?;
    let smtp_password = env::var("SMTP_PASSWORD").context("SMTP_PASSWORD must be set")?;
    let smtp_from = env::var("SMTP_FROM").unwrap_or_else(|_| "noreply@caxur.com".to_string());
    let app_name = env::var("APP_NAME").unwrap_or_else(|_| "Caxur".to_string());
    let smtp_tls_enabled = env::var("SMTP_TLS_ENABLED")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .map(|v| match v.as_str() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            other => Err(anyhow::anyhow!(
                "Invalid SMTP_TLS_ENABLED value '{}': expected true, false, 1, or 0",
                other
            )),
        })
        .transpose()?;

    let email_service = Arc::new(
        infrastructure::email::SmtpEmailService::new(
            &smtp_host,
            smtp_port,
            &smtp_username,
            &smtp_password,
            smtp_from,
            app_name.clone(),
            smtp_tls_enabled,
        )
        .map_err(|e| anyhow::anyhow!("Failed to initialize email service: {}", e))?,
    );

    let cache_service = Arc::new(infrastructure::cache::MokaCacheService::new(1000));

    let storage_service = Arc::new(infrastructure::storage::s3::S3StorageService::new());
    storage_service
        .init_bucket()
        .await
        .context("Failed to initialize storage bucket")?;

    let admin_url = env::var("ADMIN_URL").context("ADMIN_URL must be set")?;
    let client_url = env::var("CLIENT_URL").context("CLIENT_URL must be set")?;
    let api_url = env::var("API_URL")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("http://localhost:{}", port));
    let cors_allowed_origins = env::var("CORS_ALLOWED_ORIGINS").unwrap_or_default();
    let max_upload_size_mb = env::var("MAX_UPLOAD_SIZE_MB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(10)
        .max(1);
    let presigned_url_expiry_secs = env::var("STORAGE_PRESIGNED_URL_EXPIRY_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(3600)
        .clamp(1, 604_800);
    let rate_limit_auth_per_minute = env::var("RATE_LIMIT_AUTH_PER_MINUTE")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(10);
    let rate_limit_per_minute = env::var("RATE_LIMIT_PER_MINUTE")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300);
    let rate_limit_public_per_minute = env::var("RATE_LIMIT_PUBLIC_PER_MINUTE")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    let swagger_enabled = env::var("SWAGGER_ENABLED")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let config = infrastructure::state::AppConfig {
        api_url,
        admin_url,
        client_url,
        app_name,
        cors_allowed_origins,
        access_token_expiry,
        refresh_token_expiry,
        max_upload_size_mb,
        presigned_url_expiry_secs,
        rate_limit_auth_per_minute,
        rate_limit_per_minute,
        rate_limit_public_per_minute,
        swagger_enabled,
    };

    let state = infrastructure::state::AppState::new(
        pool,
        auth_service,
        email_service,
        cache_service,
        storage_service,
        config,
    );

    let app = presentation::router::app(state)?;

    let host: IpAddr = env::var("HOST")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let addr = SocketAddr::new(host, port);
    tracing::debug!("listening on {}", addr);
    let listener = TcpListener::bind(addr).await?;

    Ok((listener, app))
}
