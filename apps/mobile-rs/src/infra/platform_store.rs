// Platform token stores. Both platforms keep the token JSON in OS secure
// storage (Android Keystore / iOS Keychain); this module is the in-process
// façade selected at compile time.

use std::path::Path;
use std::sync::Arc;

use crate::ports::TokenStore;

pub fn platform_token_store(_data_dir: &Path) -> Arc<dyn TokenStore> {
    #[cfg(target_os = "android")]
    {
        Arc::new(AndroidTokenStore)
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(IosTokenStore)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(MemoryTokenStore::default())
    }
}

#[derive(Default)]
pub struct MemoryTokenStore {
    inner: std::sync::Mutex<Option<crate::model::AuthTokens>>,
}

impl TokenStore for MemoryTokenStore {
    fn read(
        &self,
    ) -> crate::ports::BoxFuture<'_, Result<Option<crate::model::AuthTokens>, String>> {
        Box::pin(async { Ok(self.inner.lock().unwrap().clone()) })
    }

    fn write(
        &self,
        tokens: crate::model::AuthTokens,
    ) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.inner.lock().unwrap() = Some(tokens);
            Ok(())
        })
    }

    fn clear(&self) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            *self.inner.lock().unwrap() = None;
            Ok(())
        })
    }
}

#[cfg(target_os = "android")]
struct AndroidTokenStore;

#[cfg(target_os = "android")]
impl TokenStore for AndroidTokenStore {
    fn read(
        &self,
    ) -> crate::ports::BoxFuture<'_, Result<Option<crate::model::AuthTokens>, String>> {
        Box::pin(async move {
            let raw = photox_ffi::android::secure_read()?;
            match raw {
                None => Ok(None),
                Some(raw) => serde_json::from_str(&raw)
                    .map(Some)
                    .map_err(|e| format!("corrupt stored session: {e}")),
            }
        })
    }

    fn write(
        &self,
        tokens: crate::model::AuthTokens,
    ) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let raw = serde_json::to_string(&tokens).map_err(|e| format!("encode session: {e}"))?;
            photox_ffi::android::secure_write(&raw)
        })
    }

    fn clear(&self) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async { photox_ffi::android::secure_clear() })
    }
}

#[cfg(target_os = "ios")]
struct IosTokenStore;

#[cfg(target_os = "ios")]
impl TokenStore for IosTokenStore {
    fn read(
        &self,
    ) -> crate::ports::BoxFuture<'_, Result<Option<crate::model::AuthTokens>, String>> {
        Box::pin(async move {
            let raw = photox_ffi::ios::keychain_read()?;
            match raw {
                None => Ok(None),
                Some(raw) => serde_json::from_str(&raw)
                    .map(Some)
                    .map_err(|e| format!("corrupt stored session: {e}")),
            }
        })
    }

    fn write(
        &self,
        tokens: crate::model::AuthTokens,
    ) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let raw = serde_json::to_string(&tokens).map_err(|e| format!("encode session: {e}"))?;
            photox_ffi::ios::keychain_write(&raw)
        })
    }

    fn clear(&self) -> crate::ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async { photox_ffi::ios::keychain_clear() })
    }
}
