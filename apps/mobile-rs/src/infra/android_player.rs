use std::sync::Mutex;

use crate::model::MediaSource;
use crate::ports::{BoxFuture, PlayerApi};

/// Android playback via the hand-compiled `AndroidHelpers` Java bridge. The
/// helper owns a `VideoView` overlay positioned by the viewer UI; this struct
/// just forwards transport commands and polls the helper's volatile state.
pub struct AndroidPlayer {
    loaded_uri: Mutex<Option<String>>,
}

impl AndroidPlayer {
    pub fn new() -> Self {
        Self {
            loaded_uri: Mutex::new(None),
        }
    }
}

impl Default for AndroidPlayer {
    fn default() -> Self {
        Self::new()
    }
}

fn dispatch(request: &'static str, args: [String; 4]) -> Result<String, String> {
    photox_ffi::android::dispatch(
        request,
        [
            args[0].as_str(),
            args[1].as_str(),
            args[2].as_str(),
            args[3].as_str(),
        ],
    )
}

fn empty() -> [String; 4] {
    [String::new(), String::new(), String::new(), String::new()]
}

fn millis(raw: &str) -> Option<f64> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|value| *value >= 0)
        .map(|value| value as f64 / 1000.0)
}

impl PlayerApi for AndroidPlayer {
    fn load(&self, source: MediaSource) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let already = {
                let guard = self.loaded_uri.lock().unwrap_or_else(|e| e.into_inner());
                guard.as_deref() == Some(source.uri.as_str())
            };
            if already {
                return Ok(());
            }
            *self.loaded_uri.lock().unwrap_or_else(|e| e.into_inner()) = None;
            dispatch(
                "videoLoad",
                [
                    source.uri.clone(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            )?;
            *self.loaded_uri.lock().unwrap_or_else(|e| e.into_inner()) = Some(source.uri);
            Ok(())
        })
    }

    fn play(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { dispatch("videoPlay", empty()).map(|_| ()) })
    }

    fn pause(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { dispatch("videoPause", empty()).map(|_| ()) })
    }

    fn seek(&self, position_secs: f64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let millis = (position_secs.max(0.0) * 1000.0).round() as i64;
            dispatch(
                "videoSeek",
                [
                    millis.to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            )
            .map(|_| ())
        })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.loaded_uri.lock().unwrap_or_else(|e| e.into_inner()) = None;
            dispatch("videoStop", empty()).map(|_| ())
        })
    }

    fn position_secs(&self) -> Option<f64> {
        let loaded = self
            .loaded_uri
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if !loaded {
            return None;
        }
        let raw = dispatch("videoPosition", empty()).ok()?;
        millis(&raw)
    }

    fn duration_secs(&self) -> Option<f64> {
        let raw = dispatch("videoDuration", empty()).ok()?;
        let secs = millis(&raw)?;
        if secs > 0.0 { Some(secs) } else { None }
    }

    fn last_error(&self) -> Option<String> {
        let raw = dispatch("videoError", empty()).ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            *self.loaded_uri.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Some(trimmed.to_string())
        }
    }
}
