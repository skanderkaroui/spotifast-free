//! Spotifast's internals, exposed so diagnostics and tests can reach them.

pub mod account_cache;
pub mod api;
pub mod app;
#[cfg(target_os = "linux")]
pub mod appearance;
pub mod auth;
pub mod autoscroll;
pub mod backend;
pub mod bidi;
pub mod capabilities;
pub mod cast;
pub mod connect_state;
pub mod credentials;
#[cfg(any(test, feature = "demo"))]
pub mod demo;
pub mod device_history;
pub mod discovery;
pub mod emoji;
pub mod eq;
pub mod free_access;
pub mod free_account;
pub mod free_album_page;
pub mod free_artist;
pub mod free_books;
#[cfg(free_helper)]
pub mod free_charts;
#[cfg(free_helper)]
pub mod free_concerts;
pub mod free_controls;
pub mod free_credits;
pub mod free_curation;
pub mod free_details;
#[cfg(free_helper)]
pub mod free_discovery;
#[cfg(free_helper)]
pub mod free_episode_page;
pub mod free_folders;
#[cfg(free_helper)]
pub mod free_home;
pub mod free_library;
#[cfg(free_helper)]
pub mod free_library_saves;
#[cfg(free_helper)]
pub mod free_notifications;
#[cfg(free_helper)]
pub mod free_player;
#[cfg(free_helper)]
pub mod free_playlist_copy;
#[cfg(free_helper)]
pub mod free_playlist_edits;
#[cfg(free_helper)]
pub mod free_podcasts;
pub mod free_privacy;
pub mod free_profiles;
#[cfg(free_helper)]
pub mod free_reads;
#[cfg(free_helper)]
mod free_recommendations;
#[cfg(free_helper)]
mod free_releases;
#[cfg(free_helper)]
pub mod free_song_page;
pub mod free_taste;
pub mod history;
pub mod http;
#[cfg(target_os = "linux")]
pub mod hyprland;
pub mod i18n;
pub mod images;
pub mod liked;
pub mod limiter;
pub mod link;
pub mod local_tags;
pub mod look;
pub mod lyrics;
#[cfg(target_os = "macos")]
pub mod mac_links;
pub mod mac_menu;
#[cfg(target_os = "macos")]
pub mod mac_notch;
#[cfg(target_os = "macos")]
pub mod mac_touchbar_crash_guard;
pub mod made_for_you;
pub mod milkdrop;
pub mod model;
pub mod motion;
pub mod new_releases;
pub mod notch;
pub mod opener;
pub mod paths;
pub mod player;
pub mod playlist_cover;
pub mod power;
pub mod prerelease;
pub mod resample;
pub mod session_reads;
pub mod settings;
pub mod single_instance;
pub mod sink;
pub mod skin;
pub mod skin_previews;
pub mod soloist;
pub mod sonos;
mod storage;
pub mod system_fonts;
pub mod terminate;
pub mod theme;
pub mod thumbbar;
pub mod ui;
pub mod updates;
pub mod util;
pub mod vis;
#[cfg(free_helper)]
pub mod web_player;
pub mod winamp;
pub mod window;
pub mod zeroconf;
