use crate::infrastructure::state::AppConfig;
use axum::http::{HeaderValue, Method, header};
use tower_http::cors::{Any, CorsLayer};

#[derive(Debug, PartialEq, Eq)]
pub enum ResolvedCorsOrigins {
    Any,
    List(Vec<HeaderValue>),
}

fn parse_origin_header(raw: &str) -> anyhow::Result<HeaderValue> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid CORS origin '{}': must start with http:// or https://",
                raw
            )
        })?;

    if rest.is_empty() || rest.contains(['/', '?', '#']) {
        return Err(anyhow::anyhow!(
            "Invalid CORS origin '{}': must be scheme://host[:port] without path or query",
            raw
        ));
    }

    trimmed
        .parse::<HeaderValue>()
        .map_err(|e| anyhow::anyhow!("Invalid CORS origin '{}': {}", raw, e))
}

pub fn resolve_cors_origins(config: &AppConfig) -> anyhow::Result<ResolvedCorsOrigins> {
    let explicit: Vec<&str> = config
        .cors_allowed_origins
        .split(',')
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .collect();

    if explicit.len() == 1 && explicit[0] == "*" {
        return Ok(ResolvedCorsOrigins::Any);
    }

    if explicit.contains(&"*") {
        return Err(anyhow::anyhow!(
            "CORS wildcard '*' cannot be combined with specific origins"
        ));
    }

    let raw_origins: Vec<&str> = if explicit.is_empty() {
        vec![
            config.api_url.as_str(),
            config.admin_url.as_str(),
            config.client_url.as_str(),
        ]
    } else {
        explicit
    };

    let mut origins = Vec::new();
    for raw in raw_origins {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let header_val = parse_origin_header(trimmed)?;
        if !origins.contains(&header_val) {
            origins.push(header_val);
        }
    }

    Ok(ResolvedCorsOrigins::List(origins))
}

pub fn cors_layer(config: &AppConfig) -> anyhow::Result<CorsLayer> {
    let mut layer = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::ORIGIN,
        ])
        .expose_headers([header::CONTENT_DISPOSITION, header::CONTENT_LENGTH]);

    match resolve_cors_origins(config)? {
        ResolvedCorsOrigins::Any => {
            layer = layer.allow_origin(Any);
        }
        ResolvedCorsOrigins::List(origins) => {
            layer = layer.allow_origin(origins).allow_credentials(true);
        }
    }

    Ok(layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config(cors_allowed_origins: &str) -> AppConfig {
        AppConfig {
            api_url: "http://localhost:3000/".to_string(),
            admin_url: "http://localhost:3001".to_string(),
            client_url: "http://localhost:3002/".to_string(),
            app_name: "Caxur".to_string(),
            cors_allowed_origins: cors_allowed_origins.to_string(),
            access_token_expiry: 900,
            refresh_token_expiry: 604_800,
            max_upload_size_mb: 10,
            presigned_url_expiry_secs: 3600,
            rate_limit_auth_per_minute: 10,
            rate_limit_per_minute: 300,
            rate_limit_public_per_minute: 60,
            swagger_enabled: false,
        }
    }

    #[test]
    fn test_resolve_cors_origins_derives_defaults_when_empty_or_commas_only() {
        let cfg_empty = sample_config("");
        let resolved = resolve_cors_origins(&cfg_empty).unwrap();
        assert_eq!(
            resolved,
            ResolvedCorsOrigins::List(vec![
                HeaderValue::from_static("http://localhost:3000"),
                HeaderValue::from_static("http://localhost:3001"),
                HeaderValue::from_static("http://localhost:3002"),
            ])
        );

        let cfg_commas = sample_config(" , , ");
        let resolved_commas = resolve_cors_origins(&cfg_commas).unwrap();
        assert_eq!(resolved, resolved_commas);
    }

    #[test]
    fn test_resolve_cors_origins_explicit_list_trims_and_deduplicates() {
        let cfg = sample_config(
            " https://admin.example.com/ , https://app.example.com , https://admin.example.com , ",
        );
        let resolved = resolve_cors_origins(&cfg).unwrap();
        assert_eq!(
            resolved,
            ResolvedCorsOrigins::List(vec![
                HeaderValue::from_static("https://admin.example.com"),
                HeaderValue::from_static("https://app.example.com"),
            ])
        );
    }

    #[test]
    fn test_resolve_cors_origins_wildcard_any() {
        let cfg = sample_config(" * ");
        let resolved = resolve_cors_origins(&cfg).unwrap();
        assert_eq!(resolved, ResolvedCorsOrigins::Any);
        assert!(cors_layer(&cfg).is_ok());
    }

    #[test]
    fn test_resolve_cors_origins_rejects_mixed_wildcard() {
        let cfg = sample_config("http://localhost:3001,*");
        let err = resolve_cors_origins(&cfg).unwrap_err();
        assert!(err.to_string().contains("wildcard '*'"));
    }

    #[test]
    fn test_resolve_cors_origins_rejects_missing_scheme_or_path() {
        let cfg_no_scheme = sample_config("localhost:3001");
        assert!(resolve_cors_origins(&cfg_no_scheme).is_err());

        let cfg_with_path = sample_config("https://example.com/admin");
        assert!(resolve_cors_origins(&cfg_with_path).is_err());
    }
}
