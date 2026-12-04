//! Localized copy retained with the exact native consent, never with release notes.

use crate::i18n::tr;

/// The bounded copy delivered by the foreground UI to this operation's native owner.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Notice {
    channel: String,
    title: String,
    downloaded: String,
    ready: String,
    confirmation: String,
    installed: String,
    already_installed: String,
    cancelled: String,
    failed: String,
}

impl Notice {
    /// Capture the current locale without sending release or reading data.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn localized() -> Self {
        Self {
            channel: tr("app_update.settings_title"),
            title: tr("app_update.operation_title"),
            downloaded: tr("app_update.downloaded"),
            ready: tr("app_update.ready"),
            confirmation: tr("app_update.confirmation"),
            installed: tr("app_update.installed"),
            already_installed: tr("app_update.already_installed"),
            cancelled: tr("app_update.cancelled"),
            failed: tr("app_update.failed"),
        }
    }

    /// Check the native text bounds before accepting it as part of journal lineage.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn valid(&self) -> bool {
        let within = |text: &String, bytes| {
            !text.is_empty()
                && text.len() <= bytes
                && text.trim() == text
                && !text.chars().any(char::is_control)
        };
        within(&self.channel, 128)
            && within(&self.title, 128)
            && [
                &self.downloaded,
                &self.ready,
                &self.confirmation,
                &self.installed,
                &self.already_installed,
                &self.cancelled,
                &self.failed,
            ]
            .into_iter()
            .all(|text| within(text, 384))
    }
}
