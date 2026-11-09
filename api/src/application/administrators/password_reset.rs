use crate::domain::administrators::{AdministratorRepository, UpdateAdministrator};
use crate::domain::cache::CacheService;
use crate::domain::email::EmailService;
use crate::domain::password::PasswordHashingService;
use crate::shared::error::AppError;
use serde::Deserialize;
use std::sync::Arc;
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Deserialize, Validate, ToSchema)]
#[schema(as = AdminRequestPasswordResetRequest)]
#[serde(rename_all = "camelCase")]
pub struct RequestPasswordResetRequest {
    #[serde(deserialize_with = "crate::shared::validation::deserialize_email")]
    #[validate(email(message = "Invalid email format"))]
    pub email: String,
}

pub struct RequestPasswordResetUseCase {
    repo: Arc<dyn AdministratorRepository>,
    cache_service: Arc<dyn CacheService>,
    email_service: Arc<dyn EmailService>,
    admin_url: String,
}

impl RequestPasswordResetUseCase {
    pub fn new(
        repo: Arc<dyn AdministratorRepository>,
        cache_service: Arc<dyn CacheService>,
        email_service: Arc<dyn EmailService>,
        admin_url: String,
    ) -> Self {
        Self {
            repo,
            cache_service,
            email_service,
            admin_url,
        }
    }

    #[tracing::instrument(skip(self, req))]
    pub async fn execute(&self, req: RequestPasswordResetRequest) -> Result<(), AppError> {
        // 1. Find user by email
        let admin = match self
            .repo
            .find_by_email(&req.email)
            .await
            .map_err(AppError::InternalServerError)?
        {
            Some(a) => a,
            None => {
                // Return success even if not found to prevent email enumeration
                return Ok(());
            }
        };

        // 2. Generate a secure token
        let token = Uuid::new_v4().to_string();

        // 3. Store in cache (15 minutes TTL)
        let key = format!("admin_password_reset:{}", token);
        self.cache_service
            .set(&key, admin.id.to_string(), 900)
            .await
            .map_err(AppError::InternalServerError)?;

        // 4. Send email
        let reset_link = format!(
            "{}/reset-password?token={}",
            self.admin_url.trim_end_matches('/'),
            token
        );

        self.email_service
            .send_templated_email(
                &req.email,
                "Password Reset Request",
                "Reset Your Password",
                "<p>We received a request to reset your password for your administrator account.</p>\
                 <p>If you made this request, please click the button below to set a new password. This link will expire in 15 minutes.</p>\
                 <p>If you did not request a password reset, you can safely ignore this email.</p>",
                Some("Reset Password"),
                Some(&reset_link),
            )
            .await
            .map_err(AppError::InternalServerError)?;

        Ok(())
    }
}

#[derive(Debug, Deserialize, Validate, ToSchema)]
#[schema(as = AdminConfirmPasswordResetRequest)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPasswordResetRequest {
    #[validate(length(min = 1, message = "Token is required"))]
    pub token: String,
    #[validate(custom(function = "crate::shared::validation::validate_password_strength"))]
    pub new_password: String,
}

pub struct ConfirmPasswordResetUseCase {
    repo: Arc<dyn AdministratorRepository>,
    cache_service: Arc<dyn CacheService>,
    password_service: Arc<dyn PasswordHashingService>,
}

impl ConfirmPasswordResetUseCase {
    pub fn new(
        repo: Arc<dyn AdministratorRepository>,
        cache_service: Arc<dyn CacheService>,
        password_service: Arc<dyn PasswordHashingService>,
    ) -> Self {
        Self {
            repo,
            cache_service,
            password_service,
        }
    }

    #[tracing::instrument(skip(self, req))]
    pub async fn execute(&self, req: ConfirmPasswordResetRequest) -> Result<(), AppError> {
        let key = format!("admin_password_reset:{}", req.token);

        // 1. Get user id from cache
        let user_id_str = self
            .cache_service
            .get(&key)
            .await
            .map_err(AppError::InternalServerError)?;

        let user_id = match user_id_str {
            Some(id_str) => Uuid::parse_str(&id_str).map_err(|_| {
                AppError::InternalServerError(anyhow::anyhow!("Invalid UUID in cache"))
            })?,
            None => {
                return Err(AppError::BadRequest(
                    "Invalid or expired password reset token".to_string(),
                ));
            }
        };

        // 2. Hash new password
        let new_password_hash = self
            .password_service
            .hash_password(&req.new_password)
            .await
            .map_err(AppError::InternalServerError)?;

        // 3. Update password
        let update_struct = UpdateAdministrator {
            first_name: None,
            middle_name: None,
            last_name: None,
            suffix: None,
            contact_number: None,
            email: None,
            password_hash: Some(new_password_hash),
            email_verified_at: None,
            revoked_at: None,
        };

        self.repo
            .update(user_id, update_struct)
            .await
            .map_err(AppError::InternalServerError)?;

        // 4. Delete token from cache
        let _ = self.cache_service.delete(&key).await;

        Ok(())
    }
}
