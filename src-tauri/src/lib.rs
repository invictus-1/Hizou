//! Hizou (秘蔵): a fast, private library for your videos and images.

// The phone doesn't have all of it yet, so some of what's shared isn't used there.
#![cfg_attr(mobile, allow(dead_code))]

mod clip;
mod cut;
mod db;
mod edit;
mod exif;
mod eye;
mod gate;
mod import;
mod kept;
mod language;
mod library;
mod make;
mod media;
mod mpv;
mod player;
mod problem_list;
mod problems;
mod safe;
mod scan;
mod secure;
mod tags;
mod thumbs;
mod trash;
mod trouble;
pub mod vault;
mod vfs;
mod words;

#[cfg(desktop)]
mod ai;
#[cfg(desktop)]
mod desktop;
#[cfg(desktop)]
mod dupes;
#[cfg(desktop)]
mod files;
#[cfg(desktop)]
mod folderhost;
#[cfg(desktop)]
mod leave;
#[cfg(desktop)]
mod shutdown;
#[cfg(desktop)]
mod tagger;
#[cfg(windows)]
mod turn;
#[cfg(desktop)]
mod update;
#[cfg(desktop)]
mod win;
#[cfg(desktop)]
mod winstate;

#[cfg(mobile)]
mod phone;
#[cfg(mobile)]
#[path = "phone/win.rs"]
mod win;

// These work anywhere, so they're tested here too.
#[cfg(all(desktop, test))]
#[allow(dead_code)]
#[path = "phone/bring.rs"]
mod bring;
#[cfg(all(desktop, test))]
#[path = "phone/order.rs"]
mod order;

#[cfg(desktop)]
pub use desktop::*;
#[cfg(mobile)]
pub use phone::*;
