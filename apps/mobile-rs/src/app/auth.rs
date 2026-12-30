use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Duration, Utc};
use photox_core::{ApiError, REFRESH_SKEW_SECONDS};

use crate::model::{AuthTokens, AuthUser};
use crate::ports::{Api, Clock, TokenStore};

/// Owns the token pair and serializes refresh-token rotation.
///
/// The refresh token rotates with reuse detection, so two concurrent refreshes
/// would revoke the device session. The in-process gate plus re-reading the
/// store after acquiring it keeps rotations single-flight.
pub struct AuthManager {
    api: Arc<dyn Api>,
    store: Arc<dyn TokenStore>,
    clock: Arc<dyn Clock>,
    tokens: RwLock<Option<AuthTokens>>,
    restored: AtomicBool,
    restore_gate: tokio::sync::Mutex<()>,
    refresh_gate: tokio::sync::Mutex<()>,
    signing_out: AtomicBool,
}

impl AuthManager {
    pub fn new(api: Arc<dyn Api>, store: Arc<dyn TokenStore>, clock: Arc<dyn Clock>) -> Self {
        Self {
            api,
            store,
            clock,
            tokens: RwLock::new(None),
            restored: AtomicBool::new(false),
            restore_gate: tokio::sync::Mutex::new(()),
            refresh_gate: tokio::sync::Mutex::new(()),
            signing_out: AtomicBool::new(false),
        }
    }

    pub fn is_signed_in(&self) -> bool {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn user(&self) -> Option<AuthUser> {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|t| t.user.clone())
    }

    pub fn snapshot(&self) -> Option<AuthTokens> {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Loads the persisted token pair once per process.
    pub async fn restore(&self) -> Result<(), ApiError> {
        if self.restored.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.restore_gate.lock().await;
        if self.restored.load(Ordering::Acquire) {
            return Ok(());
        }
        let stored = self
            .store
            .read()
            .await
            .map_err(|e| ApiError::new(None, format!("Could not read stored session: {e}")))?;
        *self.tokens.write().unwrap_or_else(|e| e.into_inner()) = stored;
        self.restored.store(true, Ordering::Release);
        Ok(())
    }

    pub async fn sign_in(&self, email: &str, password: &str) -> Result<(), ApiError> {
        self.signing_out.store(false, Ordering::Release);
        let response = self.api.sign_in(email, password).await?;
        let tokens = AuthTokens::from_response(response, self.clock.now());
        self.store
            .write(tokens.clone())
            .await
            .map_err(|e| ApiError::new(None, format!("Could not persist session: {e}")))?;
        *self.tokens.write().unwrap_or_else(|e| e.into_inner()) = Some(tokens);
        self.restored.store(true, Ordering::Release);
        Ok(())
    }

    /// Returns a usable access token, refreshing when less than the skew
    /// remains.
    pub async fn ensure_access_token(&self) -> Result<String, ApiError> {
        self.restore().await?;
        let tokens = self.snapshot().ok_or_else(not_signed_in)?;
        if self.is_access_fresh(&tokens) {
            return Ok(tokens.access_token);
        }
        self.force_refresh().await?;
        self.snapshot()
            .map(|t| t.access_token)
            .ok_or_else(not_signed_in)
    }

    pub async fn force_refresh(&self) -> Result<(), ApiError> {
        if self.signing_out.load(Ordering::Acquire) {
            return Err(ApiError::new(Some(401), "Cannot refresh while signing out")
                .with_code("AUTH_REQUIRED"));
        }
        let _gate = self.refresh_gate.lock().await;
        if self.signing_out.load(Ordering::Acquire) {
            return Err(ApiError::new(Some(401), "Cannot refresh while signing out")
                .with_code("AUTH_REQUIRED"));
        }

        let previous = self.snapshot();
        let stored = self.store.read().await.ok().flatten();
        if let Some(stored) = &stored
            && previous
                .as_ref()
                .is_none_or(|p| p.access_token != stored.access_token)
            && self.is_access_fresh(stored)
        {
            *self.tokens.write().unwrap_or_else(|e| e.into_inner()) = Some(stored.clone());
            self.restored.store(true, Ordering::Release);
            return Ok(());
        }

        let refresh_token = stored
            .or(previous)
            .map(|t| t.refresh_token)
            .ok_or_else(|| {
                ApiError::new(Some(401), "No refresh token available").with_code("AUTH_REQUIRED")
            })?;

        match self.api.refresh(&refresh_token).await {
            Ok(response) => {
                let rotated = AuthTokens::from_response(response, self.clock.now());
                self.store.write(rotated.clone()).await.map_err(|e| {
                    ApiError::new(None, format!("Could not persist rotated session: {e}"))
                })?;
                *self.tokens.write().unwrap_or_else(|e| e.into_inner()) = Some(rotated);
                self.restored.store(true, Ordering::Release);
                Ok(())
            }
            Err(error) => {
                if matches!(error.status_code, Some(400 | 401)) {
                    self.clear_session().await;
                }
                Err(error)
            }
        }
    }

    pub async fn sign_out(&self) -> Result<(), ApiError> {
        self.signing_out.store(true, Ordering::Release);
        let result = async {
            self.restore().await?;
            let _gate = self.refresh_gate.lock().await;
            let refresh_token = self.snapshot().map(|t| t.refresh_token);
            if let Some(refresh_token) = refresh_token {
                // Offline sign-out still clears locally; best effort on the wire.
                let _ = self.api.logout(&refresh_token).await;
            }
            self.clear_session().await;
            Ok(())
        }
        .await;
        self.signing_out.store(false, Ordering::Release);
        result
    }

    async fn clear_session(&self) {
        *self.tokens.write().unwrap_or_else(|e| e.into_inner()) = None;
        self.restored.store(true, Ordering::Release);
        let _ = self.store.clear().await;
    }

    fn is_access_fresh(&self, tokens: &AuthTokens) -> bool {
        let now: DateTime<Utc> = self.clock.now();
        tokens.access_expires_at > now + Duration::seconds(REFRESH_SKEW_SECONDS)
    }
}

fn not_signed_in() -> ApiError {
    ApiError::new(Some(401), "Not signed in").with_code("AUTH_REQUIRED")
}

/// Runs one authenticated API call: gets a fresh token, and retries once after
/// a forced refresh when the server answers 401.
macro_rules! authed_api {
    ($auth:expr, |$token:ident| $body:expr) => {
        async {
            let attempt: Result<_, photox_core::ApiError> = async {
                let $token = $auth.ensure_access_token().await?;
                $body.await
            }
            .await;
            match attempt {
                Err(error) if error.is_auth_error() => {
                    $auth.force_refresh().await?;
                    let $token = $auth.ensure_access_token().await?;
                    $body.await
                }
                other => other,
            }
        }
    };
}
pub(crate) use authed_api;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthTokens, AuthUser};
    use crate::ports::{BoxFuture, TokenStore};
    use chrono::TimeZone;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct FakeTokenStore {
        inner: Mutex<Option<AuthTokens>>,
    }

    impl FakeTokenStore {
        fn new(initial: Option<AuthTokens>) -> Self {
            Self {
                inner: Mutex::new(initial),
            }
        }
    }

    impl TokenStore for FakeTokenStore {
        fn read(&self) -> BoxFuture<'_, Result<Option<AuthTokens>, String>> {
            Box::pin(async { Ok(self.inner.lock().unwrap().clone()) })
        }
        fn write(&self, tokens: AuthTokens) -> BoxFuture<'_, Result<(), String>> {
            Box::pin(async move {
                *self.inner.lock().unwrap() = Some(tokens);
                Ok(())
            })
        }
        fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
            Box::pin(async {
                *self.inner.lock().unwrap() = None;
                Ok(())
            })
        }
    }

    struct FakeClock(Mutex<DateTime<Utc>>);
    impl Clock for FakeClock {
        fn now(&self) -> DateTime<Utc> {
            *self.0.lock().unwrap()
        }
    }

    struct FakeApi {
        refresh_responses: Mutex<VecDeque<Result<crate::core::AuthResponse, ApiError>>>,
        refresh_calls: Mutex<u32>,
        logouts: Mutex<u32>,
    }

    impl FakeApi {
        fn response(token: &str) -> crate::core::AuthResponse {
            crate::core::AuthResponse {
                access_token: token.into(),
                access_token_expires_in: 1800,
                refresh_token: "refresh-2".into(),
                user: crate::core::AuthUser {
                    id: "u".into(),
                    email: "e@example.com".into(),
                    role: "user".into(),
                    display_name: "n".into(),
                    created_at: String::new(),
                    updated_at: String::new(),
                },
            }
        }
    }

    impl Api for FakeApi {
        fn set_base_url(&self, _base_url: String) {}
        fn base_url(&self) -> String {
            "http://localhost".into()
        }
        fn sign_in<'a>(
            &'a self,
            _email: &'a str,
            _password: &'a str,
        ) -> BoxFuture<'a, Result<crate::core::AuthResponse, ApiError>> {
            Box::pin(async { Ok(Self::response("access-1")) })
        }
        fn refresh<'a>(
            &'a self,
            _refresh_token: &'a str,
        ) -> BoxFuture<'a, Result<crate::core::AuthResponse, ApiError>> {
            Box::pin(async move {
                *self.refresh_calls.lock().unwrap() += 1;
                self.refresh_responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| Ok(Self::response("access-2")))
            })
        }
        fn logout<'a>(&'a self, _refresh_token: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
            Box::pin(async move {
                *self.logouts.lock().unwrap() += 1;
                Ok(())
            })
        }
        fn upload_exists<'a>(
            &'a self,
            _access_token: &'a str,
            _checksums: &'a [String],
        ) -> BoxFuture<'a, Result<Vec<crate::core::FileExistsCheckHit>, ApiError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn upload_file<'a>(
            &'a self,
            _access_token: &'a str,
            _path: &'a std::path::Path,
            _original_name: &'a str,
            _mime_type: Option<&'a str>,
            _taken_at: Option<DateTime<Utc>>,
        ) -> BoxFuture<'a, Result<crate::core::AssetSummary, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn create_session<'a>(
            &'a self,
            _access_token: &'a str,
            _request: crate::core::CreateUploadSessionRequest<'a>,
        ) -> BoxFuture<'a, Result<crate::core::CreateUploadSessionResponse, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn session_status<'a>(
            &'a self,
            _access_token: &'a str,
            _upload_id: &'a str,
        ) -> BoxFuture<'a, Result<crate::core::UploadSessionStatusResponse, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn put_part<'a>(
            &'a self,
            _access_token: &'a str,
            _upload_id: &'a str,
            _part_index: u32,
            _bytes: &'a [u8],
            _sha256_hex: &'a str,
        ) -> BoxFuture<'a, Result<(), ApiError>> {
            Box::pin(async { Ok(()) })
        }
        fn complete_session<'a>(
            &'a self,
            _access_token: &'a str,
            _upload_id: &'a str,
        ) -> BoxFuture<'a, Result<crate::core::UploadCompleteResponse, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn abort_session<'a>(
            &'a self,
            _access_token: &'a str,
            _upload_id: &'a str,
        ) -> BoxFuture<'a, Result<(), ApiError>> {
            Box::pin(async { Ok(()) })
        }
        fn list_assets<'a>(
            &'a self,
            _access_token: &'a str,
            _offset: u64,
            _limit: u64,
        ) -> BoxFuture<'a, Result<crate::core::AssetListResponse, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn file_bytes<'a>(
            &'a self,
            _access_token: &'a str,
            _file_id: &'a str,
        ) -> BoxFuture<'a, Result<Vec<u8>, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn list_albums<'a>(
            &'a self,
            _access_token: &'a str,
        ) -> BoxFuture<'a, Result<Vec<crate::core::AlbumDto>, ApiError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn create_album<'a>(
            &'a self,
            _access_token: &'a str,
            _request: crate::core::CreateAlbumRequest<'a>,
        ) -> BoxFuture<'a, Result<crate::core::AlbumDto, ApiError>> {
            Box::pin(async { Err(ApiError::new(None, "unused")) })
        }
        fn album_exists<'a>(
            &'a self,
            _access_token: &'a str,
            _album_id: &'a str,
        ) -> BoxFuture<'a, Result<bool, ApiError>> {
            Box::pin(async { Ok(true) })
        }
        fn add_album_assets<'a>(
            &'a self,
            _access_token: &'a str,
            _album_id: &'a str,
            _request: crate::core::AddAssetsRequest<'a>,
        ) -> BoxFuture<'a, Result<(), ApiError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn tokens(expires_at: DateTime<Utc>) -> AuthTokens {
        AuthTokens {
            access_token: "access-1".into(),
            refresh_token: "refresh-1".into(),
            access_expires_at: expires_at,
            user: AuthUser {
                id: "u".into(),
                email: "e@example.com".into(),
                role: "user".into(),
                display_name: "n".into(),
            },
        }
    }

    #[tokio::test]
    async fn refreshes_once_when_expired_and_persists() {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let api = Arc::new(FakeApi {
            refresh_responses: Mutex::new(VecDeque::new()),
            refresh_calls: Mutex::new(0),
            logouts: Mutex::new(0),
        });
        let store = Arc::new(FakeTokenStore::new(Some(tokens(
            now - Duration::seconds(10),
        ))));
        let auth = AuthManager::new(
            api.clone(),
            store.clone(),
            Arc::new(FakeClock(Mutex::new(now))),
        );
        assert_eq!(auth.ensure_access_token().await.unwrap(), "access-2");
        assert_eq!(*api.refresh_calls.lock().unwrap(), 1);
        assert_eq!(
            store.read().await.unwrap().unwrap().refresh_token,
            "refresh-2"
        );
    }

    #[tokio::test]
    async fn concurrent_refresh_is_single_flight() {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let api = Arc::new(FakeApi {
            refresh_responses: Mutex::new(VecDeque::new()),
            refresh_calls: Mutex::new(0),
            logouts: Mutex::new(0),
        });
        let store = Arc::new(FakeTokenStore::new(Some(tokens(
            now - Duration::seconds(10),
        ))));
        let auth = Arc::new(AuthManager::new(
            api.clone(),
            store,
            Arc::new(FakeClock(Mutex::new(now))),
        ));
        let mut handles = Vec::new();
        for _ in 0..5 {
            let auth = auth.clone();
            handles.push(tokio::spawn(
                async move { auth.ensure_access_token().await },
            ));
        }
        for handle in handles {
            assert!(handle.await.unwrap().is_ok());
        }
        assert_eq!(*api.refresh_calls.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn sign_out_calls_server_and_clears_store() {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let api = Arc::new(FakeApi {
            refresh_responses: Mutex::new(VecDeque::new()),
            refresh_calls: Mutex::new(0),
            logouts: Mutex::new(0),
        });
        let store = Arc::new(FakeTokenStore::new(Some(tokens(now + Duration::hours(1)))));
        let auth = AuthManager::new(
            api.clone(),
            store.clone(),
            Arc::new(FakeClock(Mutex::new(now))),
        );
        auth.sign_out().await.unwrap();
        assert!(!auth.is_signed_in());
        assert!(store.read().await.unwrap().is_none());
        assert_eq!(*api.logouts.lock().unwrap(), 1);
    }
}
