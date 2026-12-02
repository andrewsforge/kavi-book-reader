//! Fallible platform operations, reusing the registered Android account identity.

use crate::library::backend::calibre::error::Error;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn entry(key: &str) -> Result<keyring::Entry, Error> {
    keyring::Entry::new(super::super::SERVICE, key).map_err(|_| Error::Storage)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) fn read(key: &str) -> Result<Option<String>, Error> {
    match entry(key)?.get_password() {
        Ok(json) => Ok(Some(json)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(Error::Storage),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) fn write(key: &str, json: &str) -> Result<(), Error> {
    entry(key)?.set_password(json).map_err(|_| Error::Storage)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) fn remove(key: &str) -> Result<(), Error> {
    match entry(key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(Error::Storage),
    }
}

#[cfg(target_os = "android")]
fn with<T>(
    action: impl FnOnce(
        &mut jni::JNIEnv<'_>,
        &jni::objects::JObject<'_>,
    ) -> Result<T, jni::errors::Error>,
) -> Result<T, Error> {
    super::super::android_am::with(|env, am, _| {
        let result = action(env, am);
        if result.is_err() {
            if env.exception_clear().is_err() {
                return Some(Err(Error::Storage));
            }
        }
        Some(result.map_err(|_| Error::Storage))
    })
    .ok_or(Error::Storage)?
}

#[cfg(target_os = "android")]
pub(super) fn read(key: &str) -> Result<Option<String>, Error> {
    use jni::objects::{JString, JValue};
    with(|env, am| {
        let Some(account) = super::super::android_am::find_account_checked(env, am, key)? else {
            return Ok(None);
        };
        let password = env
            .call_method(
                am,
                "getPassword",
                "(Landroid/accounts/Account;)Ljava/lang/String;",
                &[JValue::Object(&account)],
            )?
            .l()?;
        if password.is_null() {
            return Err(jni::errors::Error::NullPtr("Calibre credential password"));
        }
        let value: String = env.get_string(&JString::from(password))?.into();
        Ok(Some(value))
    })
}

#[cfg(target_os = "android")]
pub(super) fn write(key: &str, json: &str) -> Result<(), Error> {
    use jni::objects::{JObject, JValue};
    with(|env, am| {
        let password = env.new_string(json)?;
        if let Some(account) = super::super::android_am::find_account_checked(env, am, key)? {
            env.call_method(
                am,
                "setPassword",
                "(Landroid/accounts/Account;Ljava/lang/String;)V",
                &[JValue::Object(&account), JValue::Object(&password)],
            )?;
        } else {
            let account = super::super::android_am::new_account(env, key)
                .ok_or(jni::errors::Error::NullPtr("Calibre account"))?;
            let added = env
                .call_method(
                    am,
                    "addAccountExplicitly",
                    "(Landroid/accounts/Account;Ljava/lang/String;Landroid/os/Bundle;)Z",
                    &[
                        JValue::Object(&account),
                        JValue::Object(&password),
                        JValue::Object(&JObject::null()),
                    ],
                )?
                .z()?;
            if !added {
                return Err(jni::errors::Error::NullPtr("Calibre account not added"));
            }
        }
        Ok(())
    })
}

#[cfg(target_os = "android")]
pub(super) fn remove(key: &str) -> Result<(), Error> {
    use jni::objects::JValue;
    with(|env, am| {
        if let Some(account) = super::super::android_am::find_account_checked(env, am, key)? {
            let removed = env
                .call_method(
                    am,
                    "removeAccountExplicitly",
                    "(Landroid/accounts/Account;)Z",
                    &[JValue::Object(&account)],
                )?
                .z()?;
            if !removed {
                return Err(jni::errors::Error::NullPtr("Calibre account not removed"));
            }
        }
        Ok(())
    })
}

#[cfg(target_os = "ios")]
pub(super) fn read(_key: &str) -> Result<Option<String>, Error> {
    Ok(None)
}
#[cfg(target_os = "ios")]
pub(super) fn write(_key: &str, _json: &str) -> Result<(), Error> {
    Err(Error::Storage)
}
#[cfg(target_os = "ios")]
pub(super) fn remove(_key: &str) -> Result<(), Error> {
    Ok(())
}
