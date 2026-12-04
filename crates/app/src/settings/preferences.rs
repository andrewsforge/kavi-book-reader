//! Serializable reader preferences and compatibility defaults.

#[cfg(target_os = "android")]
pub mod automatic_update;

use serde::{Deserialize, Serialize};

/// Screen orientation on mobile platforms.
///
/// `Auto` follows the OS sensor; `Portrait`/`Landscape` hard-lock it.
/// On desktop the value is stored but not applied to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    Portrait,
    Landscape,
    #[default]
    Auto,
}

/// Page turn animation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageAnim {
    /// Commit page turns immediately.
    Instant,
    /// Move the current and target spreads with a horizontal slide.
    Slide,
    /// Use the mobile page curl animation where supported.
    #[default]
    Curl,
}

impl PageAnim {
    /// Effective mode for fixed-layout (PDF) content: the page-curl is reflow-only,
    /// so a configured `Curl` falls back to `Slide` (Instant/Slide pass through).
    #[must_use]
    pub const fn for_fixed(self) -> Self {
        match self {
            Self::Curl => Self::Slide,
            other => other,
        }
    }

    /// Effective mode for the current platform: the page-curl (Page Flip) is a
    /// mobile-only touch metaphor, so on desktop a stored `Curl` falls back to
    /// `Slide`. On mobile every mode passes through unchanged.
    #[must_use]
    pub const fn for_platform(self) -> Self {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            match self {
                Self::Curl => Self::Slide,
                other => other,
            }
        }
    }
}

/// Library sort mode (the "Title/Author/Folders/Read" tabs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibrarySort {
    Title,
    Author,
    /// Folder-based file browser — the default mode.
    #[default]
    Folders,
    /// "Read" shelf: books by last-opened date (P-009).
    Recent,
}

/// All configurable layout, theme, and appearance parameters.
///
/// Component sizes (`scale_*`) are percentages relative to the base font size
/// `size_body`, so headings/verses/notes scale consistently with it.
// By their nature these flag settings hold several independent boolean toggles
// (mode/columns/UI and book themes) — this is not a "hidden state object".
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Transient startup gate; stored legacy page/column choices are already ready.
    #[serde(skip)]
    pub(crate) reading_mode: super::reading_mode::Initialization,
    /// Reject geometry captured before a newer explicit settings reset.
    #[serde(skip)]
    pub(crate) reading_mode_generation: u64,
    /// Read failures fence persistence independently of the in-memory reset mode.
    #[serde(skip)]
    pub(crate) save_blocked: bool,
    /// Paged mode (`true`) versus scroll (`false`).
    pub paged: bool,
    /// Two columns in paged mode versus one.
    pub two_col: bool,
    /// Page turn animation mode.
    #[serde(default)]
    pub page_anim: PageAnim,
    /// Dark UI theme (panels, library, table of contents). Independent of the book theme.
    #[serde(default, alias = "dark")]
    pub ui_dark: bool,
    /// Dark book-content theme (background/text/notes). Independent of the UI theme.
    #[serde(default)]
    pub content_dark: bool,
    /// Font family identifiers (see the `fonts` module).
    pub font_body: String,
    pub font_heading: String,
    pub font_note: String,
    pub font_verse: String,
    /// Base font size in pixels.
    pub size_body: u8,
    /// Component scales in percent (100 = 1.0×).
    pub scale_heading: u16,
    pub scale_note: u16,
    pub scale_verse: u16,
    /// Body-text line spacing in percent of the font size (162 = 1.62×).
    /// Measured by the webview as a regular style (line-height); the pagination
    /// model mirrors the actual step — it does no calculations of its own.
    #[serde(default = "default_line_height")]
    pub line_height: u16,
    /// Footnote line spacing in percent of the note font size, independent of body text.
    /// Legacy profiles keep the paged footer's 162%; scroll notes now share that value.
    #[serde(default = "default_line_height")]
    pub note_line_height: u16,
    /// Header (top bar) font size in percent of the base (100 = 1.0×).
    #[serde(default = "default_header_scale")]
    pub header_scale: u16,
    /// Page margins in pixels.
    pub margin_left: u16,
    pub margin_right: u16,
    pub margin_top: u16,
    pub margin_bottom: u16,
    /// Inner gutter between columns/pages in pixels.
    pub gutter: u16,
    /// Background color (CSS hex).
    pub bg_color: String,
    /// Plain-paper color for dark content mode; legacy profiles keep the old dark gray.
    #[serde(default = "default_dark_background")]
    pub bg_color_dark: String,
    /// Path to the background image, if set.
    pub bg_image: Option<String>,
    /// Local book library folder, if selected.
    #[serde(default)]
    pub library_dir: Option<String>,
    /// Screen orientation on mobile platforms (ignored on desktop).
    #[serde(default)]
    pub orientation: Orientation,
    /// Header text color (page numbers, book title, current chapter).
    #[serde(default = "default_muted_color")]
    pub header_color: String,
    /// Footnote color (the block at the bottom of the page/strip and the numeric markers in text).
    #[serde(default = "default_muted_color")]
    pub note_color: String,
    /// Color of the divider lines of the top bar and the footnote footer.
    #[serde(default = "default_divider_color")]
    pub divider_color: String,
    /// Screen-off timeout in minutes (mobile OS only): while reading, the screen
    /// is kept on, overriding the system timeout; it turns off after
    /// `screen_timeout` minutes of inactivity.
    #[serde(default = "default_screen_timeout")]
    pub screen_timeout: u16,
    /// Reader screen brightness (mobile OS only), 0–100: a single two-part
    /// control. 50–100 → hardware brightness (screenBrightness 0.0→1.0, sparing
    /// the battery by lowering the backlight); 0–50 → backlight at minimum, with
    /// a dimming overlay growing over the content (up to ~0.85, below the hardware floor).
    /// 100 = maximum (default).
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    /// Whether the in-reader brightness gesture has explicitly set [`Self::brightness`].
    #[serde(default)]
    pub brightness_manual: bool,
    /// Library sort; switching tabs is persisted here.
    #[serde(default)]
    pub lib_sort: LibrarySort,
    /// Book libraries (P-010): Vec order = order of addition.
    /// The active one is NOT stored — it is derived from the last opened book.
    #[serde(default)]
    pub libraries: Vec<LibraryDef>,
    /// Forced UI language code (`"en"`/`"ru"`); `None` means auto-detect from
    /// the OS. Set via the language selector in settings.
    #[serde(default)]
    pub language: Option<String>,
}

/// A single library: a numeric id (the identity of cache entries) and a required
/// Secret-free URI (`file://…`, `smb://…` or a canonical Calibre source locator).
/// Credentials live only in the OS store; existing serialized records are unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryDef {
    pub id: u32,
    pub uri: String,
}

impl Settings {
    /// Local library root by id (via the URI backend of its scheme);
    /// `None` if there is no such library or the scheme is unsupported ("unavailable").
    #[must_use]
    pub fn library_root(&self, id: u32) -> Option<String> {
        let lib = self.libraries.iter().find(|l| l.id == id)?;
        crate::library::backend::uri_root(&lib.uri)
    }

    /// Next free library id (max + 1, starting at 1).
    #[must_use]
    pub fn next_library_id(&self) -> u32 {
        self.libraries.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }
}

/// Default muted color for header/footnotes (same as the former `--content-muted`).
fn default_muted_color() -> String {
    "#6b6b6b".to_owned()
}

/// Default divider-line color (the former hardcoded light gray `--content-line`).
fn default_divider_color() -> String {
    "#d8d4cc".to_owned()
}

/// Default timeout for releasing the screen-on hold (15 minutes): after this many
/// minutes of inactivity we clear `FLAG_KEEP_SCREEN_ON`, after which the device
/// sleeps per its own system setting.
const fn default_screen_timeout() -> u16 {
    15
}

/// Default reader brightness — maximum (the user lowers it by swiping near the left edge).
pub(super) const fn default_brightness() -> u8 {
    100
}

/// Default line spacing (162% = 1.62× of the font size) — the former hardcoded
/// value, now configurable; `serde(default)` migrates old settings.
const fn default_line_height() -> u16 {
    162
}

/// Default header font size (100% — the former fixed value); `serde(default)`
/// migrates old settings.
const fn default_header_scale() -> u16 {
    100
}

fn default_dark_background() -> String {
    "#16181c".to_owned()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            reading_mode: super::reading_mode::Initialization::Pending,
            reading_mode_generation: 0,
            save_blocked: false,
            paged: true,
            two_col: false,
            page_anim: PageAnim::default(),
            ui_dark: false,
            content_dark: false,
            font_body: "serif".to_owned(),
            font_heading: "serif".to_owned(),
            font_note: "serif".to_owned(),
            font_verse: "serif".to_owned(),
            size_body: 19,
            scale_heading: 140,
            scale_note: 82,
            scale_verse: 100,
            line_height: default_line_height(),
            note_line_height: default_line_height(),
            header_scale: default_header_scale(),
            margin_left: 28,
            margin_right: 28,
            margin_top: 28,
            margin_bottom: 28,
            gutter: 48,
            bg_color: "#fdfdfb".to_owned(),
            bg_color_dark: default_dark_background(),
            bg_image: None,
            library_dir: None,
            orientation: Orientation::Auto,
            header_color: default_muted_color(),
            note_color: default_muted_color(),
            divider_color: default_divider_color(),
            screen_timeout: default_screen_timeout(),
            brightness: default_brightness(),
            brightness_manual: false,
            lib_sort: LibrarySort::Folders,
            libraries: Vec::new(),
            language: None,
        }
    }
}
