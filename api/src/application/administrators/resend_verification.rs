use crate::domain::administrators::AdministratorRepository;
use crate::domain::auth::AuthService;
use crate::domain::email::EmailService;
use crate::shared::error::AppError;
use std::sync::Arc;
use uuid::Uuid;

pub struct ResendVerificationUseCase {
    repo: Arc<dyn AdministratorRepository>,
    auth_service: Arc<dyn AuthService>,
    email_service: Arc<dyn EmailService>,
    admin_url: String,
    app_name: String,
}

impl ResendVerificationUseCase {
    pub fn new(
        repo: Arc<dyn AdministratorRepository>,
        auth_service: Arc<dyn AuthService>,
        email_service: Arc<dyn EmailService>,
        admin_url: String,
        app_name: String,
    ) -> Self {
        Self {
            repo,
            auth_service,
            email_service,
            admin_url,
            app_name,
        }
    }

    #[tracing::instrument(skip(self))]
    pub async fn execute(&self, id: Uuid) -> Result<(), AppError> {
        let admin = self
            .repo
            .find_by_id(id)
            .await
            .map_err(AppError::InternalServerError)?
            .ok_or_else(|| AppError::NotFound("Administrator not found".to_string()))?;

        if admin.email_verified_at.is_some() {
            return Err(AppError::BadRequest(
                "Email is already verified".to_string(),
            ));
        }

        let token = self
            .auth_service
            .generate_verification_token(admin.id, "admin".to_string())
            .map_err(AppError::InternalServerError)?;

        let set_password_link = format!(
            "{}/set-password?token={}",
            self.admin_url.trim_end_matches('/'),
            token
        );

        let email_subject = format!("{} Admin - Verify Email and Set Password", self.app_name);
        let email_title = "Account Verification";
        let email_content = format!(
            "<p>Hello {} {},</p><p>Please verify your email and set your password by clicking the button below to gain access to your account.</p>",
            admin.first_name, admin.last_name
        );

        self.email_service
            .send_templated_email(
                &admin.email,
                &email_subject,
                email_title,
                &email_content,
                Some("Verify and Set Password"),
                Some(&set_password_link),
            )
            .await
            .map_err(|e| {
                tracing::error!("Failed to resend verification email: {:?}", e);
                AppError::InternalServerError(anyhow::anyhow!("Failed to send email"))
            })?;

        Ok(())
    }
}
