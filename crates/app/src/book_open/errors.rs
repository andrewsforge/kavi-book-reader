//! Localized terminal errors for one owned book-opening attempt.

use super::worker::Failure;
use crate::i18n::tr;

pub(super) fn message(error: &Failure) -> String {
    if let Failure::Calibre(error) = error {
        return error.message();
    }
    let key = match error {
        Failure::Offline => "net_open.offline",
        Failure::Timeout => "net_open.timeout",
        Failure::Worker | Failure::Cancelled | Failure::Calibre(_) | Failure::Formats(_) => {
            "net_open.failed"
        }
        Failure::Network(detail) => {
            let text = detail.to_ascii_lowercase();
            if text.contains("network unavailable") {
                "net_open.offline"
            } else if text.contains("timeout") || text.contains("timed out") {
                "net_open.timeout"
            } else if [
                "logon",
                "access denied",
                "accessdenied",
                "access_denied",
                "sspi",
            ]
            .iter()
            .any(|s| text.contains(s))
            {
                "net_open.access"
            } else if [
                "file not found",
                "objectnamenotfound",
                "object_name_not_found",
                "no such file",
            ]
            .iter()
            .any(|s| text.contains(s))
            {
                "net_open.file_missing"
            } else if [
                "invalidaddress",
                "invalid address",
                "name or service",
                "failed to lookup",
                "nodename",
            ]
            .iter()
            .any(|s| text.contains(s))
            {
                "net_open.resolve"
            } else {
                "net_open.library"
            }
        }
    };
    tr(key)
}
