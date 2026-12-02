//! Explicit reading overrides, separate from device preferences and legacy paper fields.

use crate::settings::{PageAnim, Settings};
use serde::{Deserialize, Serialize};

macro_rules! preferences {
    ($($variant:ident, $field:ident: $ty:ty;)+) => {
        /// Only fields edited for this book are persisted; absent fields inherit live defaults.
        #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub struct Reading {
            $(#[doc = concat!("Optional book override for `", stringify!($field), "`.")]
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub $field: Option<$ty>,)+
        }

        /// One typed reading preference; device and library fields cannot enter this API.
        pub enum Edit { $(#[doc = concat!("Set `", stringify!($field), "`.")] $variant($ty),)+ }

        impl Reading {
            /// Apply only explicitly stored fields, without copying a global Settings record.
            #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
            pub(crate) fn apply(&self, settings: &mut Settings) {
                $(if let Some(value) = &self.$field { settings.$field.clone_from(value); })+
                // Paged=true alone still inherits an unresolved viewport column default.
                if self.paged == Some(false) || self.two_col.is_some() {
                    settings.reading_mode = crate::settings::reading_mode::Initialization::Ready;
                }
            }
            /// Whether this book has no reading overrides.
            pub(crate) const fn inherited(&self) -> bool { $(self.$field.is_none() &&)+ true }
        }

        impl Edit {
            /// Apply an explicit global edit, preserving the first-run mode contract.
            #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
            pub(crate) fn apply(self, settings: &mut Settings) {
                let columns = matches!(self, Self::TwoCol(_));
                let paged = matches!(self, Self::Paged(_));
                match self { $(Self::$variant(value) => settings.$field = value,)+ }
                if columns { settings.choose_columns(settings.two_col); }
                if paged { settings.choose_paged(settings.paged); }
            }
            /// Store one explicit override, including a value equal to its current default.
            #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
            pub(crate) fn store(self, reading: &mut Reading) {
                match self { $(Self::$variant(value) => reading.$field = Some(value),)+ }
            }
        }
    };
}

preferences! {
    FontBody, font_body: String;
    FontHeading, font_heading: String;
    FontVerse, font_verse: String;
    FontNote, font_note: String;
    SizeBody, size_body: u8;
    ScaleHeading, scale_heading: u16;
    ScaleVerse, scale_verse: u16;
    ScaleNote, scale_note: u16;
    HeaderScale, header_scale: u16;
    LineHeight, line_height: u16;
    NoteLineHeight, note_line_height: u16;
    MarginLeft, margin_left: u16;
    MarginRight, margin_right: u16;
    MarginTop, margin_top: u16;
    MarginBottom, margin_bottom: u16;
    Gutter, gutter: u16;
    HeaderColor, header_color: String;
    NoteColor, note_color: String;
    DividerColor, divider_color: String;
    Paged, paged: bool;
    TwoCol, two_col: bool;
    PageAnim, page_anim: PageAnim;
}
