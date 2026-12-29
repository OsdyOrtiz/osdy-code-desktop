//! Remote access from a phone (docs/adr/0005-remote-access-over-tailscale.md):
//! the contract the desktop's remote bridge speaks with Osdy Code Go, the
//! mobile app, and the conversation's wire form.

pub mod accounts;
pub mod activity;
pub mod composer;
pub mod devices;
pub mod engram;
pub mod folders;
pub mod genui;
pub mod git;
pub mod git_detail;
pub mod images;
pub mod inventory;
pub mod pairing;
pub mod pal;
pub mod previews;
pub mod profiles;
pub mod protocol;
pub mod proxy;
pub mod push;
pub mod relay;
pub mod review;
pub mod route;
pub mod sessions;
pub mod subscription;
pub mod tailscale;
pub mod terminals;
pub mod uploads;
pub mod usage;
pub mod wire;
