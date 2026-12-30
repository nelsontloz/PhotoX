use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::core::AuthUser as WireAuthUser;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub role: String,
    pub display_name: String,
}

impl From<WireAuthUser> for AuthUser {
    fn from(user: WireAuthUser) -> Self {
        Self {
            id: user.id,
            email: user.email,
            role: user.role,
            display_name: user.display_name,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at: DateTime<Utc>,
    pub user: AuthUser,
}

impl AuthTokens {
    pub fn from_response(response: crate::core::AuthResponse, now: DateTime<Utc>) -> Self {
        Self {
            access_token: response.access_token,
            refresh_token: response.refresh_token,
            access_expires_at: now + Duration::seconds(response.access_token_expires_in),
            user: response.user.into(),
        }
    }
}
