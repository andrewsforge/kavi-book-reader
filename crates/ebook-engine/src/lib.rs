//! # ebook-engine
//!
//! A universal parsing and layout engine for ebooks in pure Rust.
//!
//! The goal is to reproduce, with **our own** implementation, what crengine/CoolReader
//! can do (FB2, FB3, EPUB, …), but idiomatically in Rust and under a permissive license.
//! crengine is used only as an architectural learning reference, not as a
//! source of code.
//!
//! ## Pipeline
//!
//! ```text
//! file -> container -> format parsing -> DOM -> styles -> layout -> pagination -> render
//! ```
//!
//! ## Module map (added as they are implemented)
//!
//! | Layer | Module | Off-the-shelf / our own |
//! |------|--------|----------------|
//! | Container (zip / OPC) | `container` | `zip` + our own (EPUB and FB3 share OPC) |
//! | Encodings (cp1251 etc.) | `encoding` | `encoding_rs` |
//! | Format parsers | `formats::{fb2, fb3, epub, md, txt}` | our own (FB2 = XML + tag dictionary) |
//! | Document model | `dom` | our own |
//! | Styles / CSS | `style` | `simplecss` + our own value parsing |
//! | Font metrics | `metrics` | measured in the webview (canvas); no font engines of our own |
//! | Line breaking | `linebreak` | our own (greedy over word widths) |
//! | Pagination | `paginate` | our own (ideas from lvpagesplitter) |
//! | Navigation / position | `locator` | our own |
//! | Render | — | webview/Dioxus (slices along atom boundaries) |
//!
//! ## Implementation order
//!
//! 1. **FB2** — the simplest format (a single XML, no CSS).
//! 2. **EPUB** — adds `container` (zip/OPC) + `style` (CSS).
//! 3. **FB3** — the same OPC path, with its own container parser.

#![forbid(unsafe_code)]

pub mod book;
pub mod container;
pub mod cover;
pub mod dom;
pub mod encoding;
pub mod formats;
pub mod html;
pub mod linebreak;
pub mod locator;
pub mod metrics;
pub mod paginate;
pub mod search;
pub mod source;
pub mod style;

/// Crate version (from `Cargo.toml`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Keep a getter/constructor const when diagnostics are absent and traceable in logical debug builds.
/// Both configurations retain the same signature, attributes and single source body.
#[macro_export]
macro_rules! traceable_const {
    ($(#[$meta:meta])* $visibility:vis fn $name:ident($($args:tt)*) $(-> $result:ty)? $body:block) => {
        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
        $(#[$meta])*
        $visibility const fn $name($($args)*) $(-> $result)? $body
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        $(#[$meta])*
        $visibility fn $name($($args)*) $(-> $result)? $body
    };
}
