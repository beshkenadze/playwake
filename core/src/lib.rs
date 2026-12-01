//! The Playwake core: everything but the UI and the platform's own media
//! decode and present. The SteamOS app, its media worker and the iOS/Mac
//! client all build on it.

pub mod cloud;
pub mod covers;
pub mod decoder;
pub mod device;
pub mod handshake;
pub mod input;
pub mod journal;
pub mod library;
pub mod menu;
pub mod nal;
pub mod pacing;
pub mod pc;
pub mod retry;
pub mod route;
pub mod sdp;
pub mod session_store;
pub mod shortcuts;
pub mod stream_menu;
pub mod wire;
pub mod xbox;

/// The GameStream protocol the PC streams use, for the frontends.
pub use gamestream;
