use crate::domain::administrators::AdminPermissionsAndStatus;
use crate::domain::cache::CacheService;
use crate::domain::email::EmailService;
use crate::domain::storage::StorageService;
use crate::infrastructure::auth::JwtAuthService;
use crate::infrastructure::db::DbPool;
use axum::extract::FromRef;
use moka::sync::Cache;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub api_url: String,
    pub admin_url: String,
    pub client_url: String,
    pub app_name: String,
    pub cors_allowed_origins: String,
    pub access_token_expiry: i64,
    pub refresh_token_expiry: i64,
    pub max_upload_size_mb: usize,
    pub presigned_url_expiry_secs: u64,
    pub rate_limit_auth_per_minute: u64,
    pub rate_limit_per_minute: u64,
    pub rate_limit_public_per_minute: u64,
    pub swagger_enabled: bool,
}

/// Application state shared across handlers
#[derive(Clone)]
pub struct AppState {
    pub pool: DbPool,
    pub auth_service: Arc<JwtAuthService>,
    pub email_service: Arc<dyn EmailService>,
    pub cache_service: Arc<dyn CacheService>,
    pub storage_service: Arc<dyn StorageService>,
    pub config: AppConfig,
    pub admin_permissions_cache: Cache<Uuid, AdminPermissionsAndStatus>,
}

impl AppState {
    pub fn new(
        pool: DbPool,
        auth_service: Arc<JwtAuthService>,
        email_service: Arc<dyn EmailService>,
        cache_service: Arc<dyn CacheService>,
        storage_service: Arc<dyn StorageService>,
        config: AppConfig,
    ) -> Self {
        let admin_permissions_cache = Cache::builder()
            .max_capacity(1000)
            .time_to_live(Duration::from_secs(10))
            .build();

        Self {
            pool,
            auth_service,
            email_service,
            cache_service,
            storage_service,
            config,
            admin_permissions_cache,
        }
    }
}

impl FromRef<AppState> for DbPool {
    fn from_ref(app_state: &AppState) -> Self {
        app_state.pool.clone()
    }
}

impl FromRef<AppState> for Arc<JwtAuthService> {
    fn from_ref(app_state: &AppState) -> Self {
        app_state.auth_service.clone()
    }
}

impl FromRef<AppState> for Arc<dyn EmailService> {
    fn from_ref(app_state: &AppState) -> Self {
        app_state.email_service.clone()
    }
}

impl FromRef<AppState> for Arc<dyn CacheService> {
    fn from_ref(app_state: &AppState) -> Self {
        app_state.cache_service.clone()
    }
}

impl FromRef<AppState> for Arc<dyn StorageService> {
    fn from_ref(app_state: &AppState) -> Self {
        app_state.storage_service.clone()
    }
}
