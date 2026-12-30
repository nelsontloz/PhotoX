pub mod http;
pub mod platform_media;
pub mod platform_net;
pub mod platform_player;
pub mod platform_store;
pub mod store;

#[cfg(target_os = "android")]
pub mod android_media;
#[cfg(target_os = "android")]
pub mod android_net;
#[cfg(target_os = "android")]
pub mod android_player;

#[cfg(target_os = "ios")]
pub mod ios_media;
#[cfg(target_os = "ios")]
pub mod ios_net;
#[cfg(target_os = "ios")]
pub mod ios_player;
