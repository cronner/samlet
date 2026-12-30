// Ported from mautrix-meta's messagix (pkg/messagix/httpclient/http.go:397-483 and
// pkg/messagix/types/error.go), AGPL-3.0-or-later.

/// Typed HTTP errors (MX `httpclient.Err*`). Returned inside `anyhow::Error` by the public
/// functions; use [`is_session_expired`] to detect the "log in again" case.
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// MX `ErrTokenInvalidated` (and `ErrUserIDIsZero`, `ErrTokenInvalidatedRedirect`): the
    /// cookies are not (or no longer) logged in.
    #[error("sessionen er udløbet, eller du er ikke logget ind – log ind igen ({0})")]
    TokenInvalidated(String),
    /// MX `ErrChallengeRequired`.
    #[error(
        "Facebook beder om et sikkerhedstjek: åbn hjemmesiden eller appen, gennemfør det, og log ind igen"
    )]
    ChallengeRequired { url: String },
    /// MX `ErrCheckpointRequired`.
    #[error("Facebook har sat kontoen på kontrol: åbn hjemmesiden eller appen, og log ind igen")]
    CheckpointRequired { url: String },
    /// MX `ErrConsentRequired`.
    #[error("Facebook beder om samtykke til nye vilkår: åbn hjemmesiden eller appen, og log ind igen")]
    ConsentRequired { url: String },
    /// MX `ErrAccountSuspended`.
    #[error("kontoen er spærret")]
    AccountSuspended { url: String },
    /// MX `ErrRateLimited` (HTTP 429).
    #[error("Meta begrænser antallet af forespørgsler fra dette netværk (HTTP 429) – prøv igen om et par minutter")]
    RateLimited,
    /// MX `ErrUnexpectedError`: HTTP status >= 400.
    #[error("serveren returnerede en uventet HTTP-status {0}")]
    UnexpectedStatus(u16),
    /// MX `ErrPageInternalServerError`.
    #[error("siden gav en intern serverfejl (HTTP 500)")]
    PageInternalServerError,
    /// MX `ErrRequestFailed`: network/TLS/proxy error.
    #[error("kunne ikke sende forespørgslen: {0}")]
    RequestFailed(String),
    /// MX `ErrResponseReadFailed`.
    #[error("kunne ikke læse svaret: {0}")]
    ResponseReadFailed(String),
    /// MX `ErrMaxRetriesReached`.
    #[error("forsøgte for mange gange: {0}")]
    MaxRetriesReached(Box<HttpError>),
    /// MX `ErrTooManyRedirects`.
    #[error("for mange omdirigeringer")]
    TooManyRedirects,
    /// MX `ErrVersionIDNotFound`.
    #[error("kunne ikke finde Lightspeed-versionens id på beskedsiden")]
    VersionIdNotFound,
    /// MX `types.ErrorResponse` returned in a JSON body (`{"error": 1357001, ...}`).
    #[error("Facebook-fejl {code}: {description}")]
    Api {
        code: i64,
        summary: String,
        description: String,
        redirect_to: String,
    },
}

/// MX `types.ErrPleaseLogIn`.
pub const ERROR_CODE_PLEASE_LOG_IN: i64 = 1357001;
/// MX `types.ErrPleaseReloadPage`.
pub const ERROR_CODE_PLEASE_RELOAD_PAGE: i64 = 1357004;

impl HttpError {
    /// The cookies are not valid any more: the user must log in again.
    pub fn is_session_expired(&self) -> bool {
        match self {
            HttpError::TokenInvalidated(_) => true,
            HttpError::Api { code, .. } => *code == ERROR_CODE_PLEASE_LOG_IN,
            HttpError::MaxRetriesReached(inner) => inner.is_session_expired(),
            _ => false,
        }
    }

    /// MX `IsPermanentRequestError`: retrying will not help.
    pub fn is_permanent(&self) -> bool {
        match self {
            HttpError::TokenInvalidated(_)
            | HttpError::ChallengeRequired { .. }
            | HttpError::CheckpointRequired { .. }
            | HttpError::ConsentRequired { .. }
            | HttpError::AccountSuspended { .. }
            | HttpError::RateLimited
            | HttpError::TooManyRedirects => true,
            HttpError::MaxRetriesReached(inner) => inner.is_permanent(),
            _ => false,
        }
    }

    /// The account needs an action on the website (challenge, checkpoint, consent, suspended).
    pub fn needs_user_action(&self) -> bool {
        matches!(
            self,
            HttpError::ChallengeRequired { .. }
                | HttpError::CheckpointRequired { .. }
                | HttpError::ConsentRequired { .. }
                | HttpError::AccountSuspended { .. }
        )
    }

    /// MX `GetErrorRedirectURL`.
    pub fn redirect_url(&self) -> Option<&str> {
        match self {
            HttpError::ChallengeRequired { url }
            | HttpError::CheckpointRequired { url }
            | HttpError::ConsentRequired { url }
            | HttpError::AccountSuspended { url } => Some(url),
            _ => None,
        }
    }
}

/// True if `err` (anywhere in its chain) means the cookies are expired or not logged in.
pub fn is_session_expired(err: &anyhow::Error) -> bool {
    err.chain()
        .filter_map(|e| e.downcast_ref::<HttpError>())
        .any(HttpError::is_session_expired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn session_expired_detection() {
        let e = HttpError::TokenInvalidated("redirected to /login.php".into());
        assert!(e.is_session_expired() && e.is_permanent());
        assert!(e.to_string().starts_with("sessionen er udløbet"));
        let wrapped: anyhow::Error = Err::<(), _>(e).context("failed to load inbox").unwrap_err();
        assert!(is_session_expired(&wrapped));
        let other = anyhow::Error::new(HttpError::UnexpectedStatus(404));
        assert!(!is_session_expired(&other));
        let api = HttpError::Api {
            code: ERROR_CODE_PLEASE_LOG_IN,
            summary: String::new(),
            description: "Please log in".into(),
            redirect_to: String::new(),
        };
        assert!(api.is_session_expired());
        let retries = HttpError::MaxRetriesReached(Box::new(HttpError::RequestFailed("x".into())));
        assert!(!retries.is_permanent());
        let c = HttpError::ChallengeRequired { url: "u".into() };
        assert_eq!(c.redirect_url(), Some("u"));
        assert!(c.needs_user_action());
    }
}
