use axum::Extension;
use sdkwork_iam_context_service::IamAppContext;

#[derive(Debug, Clone)]
pub(crate) struct AppRuntimeSubject {
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub user_id: String,
}

pub(crate) fn app_runtime_subject_from_extension(
    context: Option<Extension<IamAppContext>>,
) -> Result<AppRuntimeSubject, String> {
    let Some(Extension(context)) = context else {
        return Err("authenticated runtime context is required".to_owned());
    };
    app_runtime_subject_from_iam(&context)
}

pub(crate) fn app_runtime_subject_from_iam(
    context: &IamAppContext,
) -> Result<AppRuntimeSubject, String> {
    let tenant_id = required_context_text(&context.tenant_id, "tenant_id")?;
    let user_id = required_context_text(&context.user_id, "user_id")?;
    let organization_id = context
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        // A TENANT login is projected with the tenant-global sentinel `0`.
        // Treat it exactly like an absent organization so every payment query
        // scopes to organization_id = '0' rows only — never every organization
        // of the tenant. An ORGANIZATION login keeps its positive id and sees
        // only that organization's resources.
        .filter(|value| *value != "0")
        .map(str::to_owned);

    Ok(AppRuntimeSubject {
        tenant_id,
        organization_id,
        user_id,
    })
}

fn required_context_text(value: &str, field_name: &'static str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!(
            "authenticated runtime context {field_name} is required"
        ));
    }
    Ok(value.to_owned())
}

/// Normalizes the IAM-projected organization scope for payment queries:
/// blank values and the TENANT-login sentinel `0` mean tenant-level (None);
/// a positive organization id is kept as-is (trimmed).
#[allow(dead_code)]
pub(crate) fn normalized_organization_scope(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter(|value| *value != "0")
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_sentinel_zero_maps_to_tenant_level_scope() {
        assert_eq!(normalized_organization_scope(Some("0")), None);
        assert_eq!(normalized_organization_scope(None), None);
        assert_eq!(normalized_organization_scope(Some("  ")), None);
    }

    #[test]
    fn organization_login_keeps_its_positive_organization_id() {
        assert_eq!(normalized_organization_scope(Some("42")).as_deref(), Some("42"));
        assert_eq!(normalized_organization_scope(Some(" 7 ")).as_deref(), Some("7"));
        assert_eq!(normalized_organization_scope(Some(" 007 ")).as_deref(), Some("007"));
    }
}
