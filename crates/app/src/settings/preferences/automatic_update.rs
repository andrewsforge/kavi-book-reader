//! One device-wide preference, isolated from book settings and manual check storage.

use rustix::fs::{
    open, openat, renameat, renameat_with, unlinkat, AtFlags, Mode, OFlags, RenameFlags,
};
use rustix::io::Errno;
use std::{
    fs::File,
    io::{Read, Write},
    time::{SystemTime, UNIX_EPOCH},
};

const FILE_NAME: &str = "update-check-preference";
const ON: &[u8] = b"1:on\n";
const OFF: &[u8] = b"1:off\n";

/// The default is used only when the preference file is positively absent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preference {
    Absent,
    Enabled,
    Disabled,
}

impl Preference {
    ebook_engine::traceable_const! {
        /// A known new profile and an explicitly enabled profile can check automatically.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub fn enabled(self) -> bool {
            !matches!(self, Self::Disabled)
        }
    }
}

/// Bounded policy-storage failures without profile paths or file contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Unavailable,
    Invalid,
    Conflict,
    Uncertain,
}

/// Read the preference on the application-owned worker without creating the file.
///
/// # Errors
/// Refuses unreadable profiles or invalid/nonregular preference files instead of enabling a default.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn read() -> Result<Preference, Failure> {
    read_at(&profile()?, FILE_NAME)
}

/// Replace only this preference and acknowledge the verified result.
///
/// The application root serializes writers. Hold the profile directory across the
/// transaction; a missing parent is not an absent preference. A new file cannot
/// replace an unexpected existing record. A post-publication error is uncertain.
///
/// # Errors
/// Reports a stale preference, failed preparation or unconfirmed publication.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save(expected: Preference, enabled: bool) -> Result<Preference, Failure> {
    let profile = profile()?;
    if read_at(&profile, FILE_NAME)? != expected {
        return Err(Failure::Conflict);
    }
    let next = if enabled {
        Preference::Enabled
    } else {
        Preference::Disabled
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Unavailable)?
        .as_nanos();
    let temporary = format!(".update-pref-{}-{stamp}", std::process::id());
    let mut file = File::from(
        openat(
            &profile,
            temporary.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| Failure::Unavailable)?,
    );
    let prepared = file
        .write_all(if enabled { ON } else { OFF })
        .and_then(|()| file.sync_all());
    drop(file);
    let renamed = prepared.map_err(|_| Failure::Unavailable).and_then(|()| {
        if read_at(&profile, &temporary)? != next || read_at(&profile, FILE_NAME)? != expected {
            return Err(Failure::Conflict);
        }
        if expected == Preference::Absent {
            renameat_with(
                &profile,
                temporary.as_str(),
                &profile,
                FILE_NAME,
                RenameFlags::NOREPLACE,
            )
            .map_err(|error| {
                if error == Errno::EXIST {
                    Failure::Conflict
                } else {
                    Failure::Unavailable
                }
            })
        } else {
            renameat(&profile, temporary.as_str(), &profile, FILE_NAME)
                .map_err(|_| Failure::Unavailable)
        }
    });
    if let Err(error) = renamed {
        // Exclusive creation above owns this unpublished temporary file only.
        if unlinkat(&profile, temporary.as_str(), AtFlags::empty()).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Unpublished update preference could not be removed");
        }
        return Err(error);
    }
    profile.sync_all().map_err(|_| Failure::Uncertain)?;
    if read_at(&profile, FILE_NAME) == Ok(next) {
        Ok(next)
    } else {
        Err(Failure::Uncertain)
    }
}

fn profile() -> Result<File, Failure> {
    let directory = super::super::profile_dir().ok_or(Failure::Unavailable)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    open(directory, flags, Mode::empty())
        .map(File::from)
        .map_err(|_| Failure::Unavailable)
}

fn read_at(profile: &File, name: &str) -> Result<Preference, Failure> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let fd = match openat(profile, name, flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::NOENT) => return Ok(Preference::Absent),
        Err(Errno::LOOP) => return Err(Failure::Invalid),
        Err(_) => return Err(Failure::Unavailable),
    };
    let file = File::from(fd);
    if !file.metadata().map_err(|_| Failure::Unavailable)?.is_file() {
        return Err(Failure::Invalid);
    }
    let mut bytes = Vec::with_capacity(16);
    file.take(16)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Unavailable)?;
    match bytes.as_slice() {
        ON => Ok(Preference::Enabled),
        OFF => Ok(Preference::Disabled),
        _ => Err(Failure::Invalid),
    }
}
