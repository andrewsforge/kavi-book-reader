//! Network library credentials and their secure storage (P-011).
//!
//! Passwords are NEVER written to settings.json/URI/logs — only to the
//! OS store via the [`CredentialStore`] trait seam: desktops — the `keyring`
//! crate (Linux Secret Service/keyutils, macOS Keychain, Windows Credential
//! Manager), mobile account stores — in a separate plan.

use serde::{Deserialize, Serialize};

pub mod calibre;

/// SMB access credentials: an empty `user` = anonymous guest.
/// `domain` is an optional domain/workgroup.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmbCreds {
    pub user: String,
    pub password: String,
    pub domain: String,
}

impl SmbCreds {
    /// Anonymous guest access.
    #[must_use]
    pub fn anonymous() -> Self {
        Self::default()
    }

    /// Guest (no login)?
    #[must_use]
    pub const fn is_anonymous(&self) -> bool {
        self.user.is_empty()
    }
}

// Secrets are not printed: a manual Debug without the password.
impl std::fmt::Debug for SmbCreds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmbCreds")
            .field("user", &self.user)
            .field("domain", &self.domain)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Credential store keyed by library URI (the key is the secret-free URI).
pub trait CredentialStore {
    /// The library's credentials; `None` — not saved (= anonymous).
    fn get(&self, uri: &str) -> Option<SmbCreds>;
    /// Save/overwrite the credentials.
    fn set(&self, uri: &str, creds: &SmbCreds);
    /// Delete the entry (anonymous access / library removal).
    fn delete(&self, uri: &str);
}

/// Service name in the OS store (the desktop `keyring`).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const SERVICE: &str = "kavi-reader";

/// Desktop: the OS store via `keyring` (MIT/Apache).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub struct KeyringStore;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl CredentialStore for KeyringStore {
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    fn get(&self, uri: &str) -> Option<SmbCreds> {
        let entry = keyring::Entry::new(SERVICE, uri).ok()?;
        match entry.get_password() {
            Ok(json) => {
                let creds: Option<SmbCreds> = serde_json::from_str(&json).ok();
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!(found = creds.is_some(), user = ?creds.as_ref().map(|c| &c.user), "keyring get");
                creds
            }
            Err(e) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!(error = %e, "keyring get: no entry / error");
                let _ = &e;
                None
            }
        }
    }

    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self, creds))
    )]
    fn set(&self, uri: &str, creds: &SmbCreds) {
        let entry = match keyring::Entry::new(SERVICE, uri) {
            Ok(e) => e,
            Err(e) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(error = %e, "keyring set: Entry not created");
                let _ = &e;
                return;
            }
        };
        if let Ok(json) = serde_json::to_string(creds) {
            match entry.set_password(&json) {
                Ok(()) => {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::debug!(user = %creds.user, "keyring set: credentials saved");
                }
                Err(e) => {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::warn!(error = %e, "keyring set: write error");
                    let _ = &e;
                }
            }
        }
    }

    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    fn delete(&self, uri: &str) {
        if let Ok(entry) = keyring::Entry::new(SERVICE, uri) {
            let _ = entry.delete_credential();
        }
    }
}

/// Android (P-011 T-007): the native system account
/// store — `AccountManager` ("Settings → Passwords & accounts"). The account
/// type `app.kavi.reader` is registered by a Kotlin authenticator
/// (crates/app/android/auth); the account name is the library URI, the
/// password is the credentials JSON. Access — JNI via ndk-context (like
/// `android_files_dir`).
#[cfg(target_os = "android")]
pub struct KeyringStore;

/// The account type = applicationId (see Dioxus.toml [bundle].identifier).
#[cfg(target_os = "android")]
const ACCOUNT_TYPE: &str = "app.kavi.reader";

#[cfg(target_os = "android")]
mod android_am {
    use jni::objects::{JObject, JString, JValue};
    use jni::JNIEnv;

    /// Run `f` with the triple (env, `AccountManager`, `Context`).
    pub fn with<T>(f: impl FnOnce(&mut JNIEnv, &JObject, &JObject) -> Option<T>) -> Option<T> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let context = unsafe { JObject::from_raw(ctx.context().cast()) };
        let am = env
            .call_static_method(
                "android/accounts/AccountManager",
                "get",
                "(Landroid/content/Context;)Landroid/accounts/AccountManager;",
                &[JValue::Object(&context)],
            )
            .ok()?
            .l()
            .ok()?;
        f(&mut env, &am, &context)
    }

    /// Find an account of our type with the name `name`.
    pub fn find_account<'a>(env: &mut JNIEnv<'a>, am: &JObject, name: &str) -> Option<JObject<'a>> {
        find_account_checked(env, am, name).ok().flatten()
    }

    /// Fallible lookup for new credential adapters; existing SMB behavior stays unchanged.
    ///
    /// # Errors
    /// Propagates JNI lookup failures instead of treating them as an absent account.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn find_account_checked<'a>(
        env: &mut JNIEnv<'a>,
        am: &JObject,
        name: &str,
    ) -> Result<Option<JObject<'a>>, jni::errors::Error> {
        let jtype = env.new_string(super::ACCOUNT_TYPE)?;
        let arr = env
            .call_method(
                am,
                "getAccountsByType",
                "(Ljava/lang/String;)[Landroid/accounts/Account;",
                &[JValue::Object(&jtype)],
            )?
            .l()?;
        let arr = jni::objects::JObjectArray::from(arr);
        let len = env.get_array_length(&arr)?;
        for i in 0..len {
            let acc = env.get_object_array_element(&arr, i)?;
            let jname: JString = env
                .get_field(&acc, "name", "Ljava/lang/String;")?
                .l()?
                .into();
            let aname: String = env.get_string(&jname)?.into();
            if aname == name {
                return Ok(Some(acc));
            }
        }
        Ok(None)
    }

    /// Create an Account(name, type) object.
    pub fn new_account<'a>(env: &mut JNIEnv<'a>, name: &str) -> Option<JObject<'a>> {
        let jname = env.new_string(name).ok()?;
        let jtype = env.new_string(super::ACCOUNT_TYPE).ok()?;
        env.new_object(
            "android/accounts/Account",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&jname), JValue::Object(&jtype)],
        )
        .ok()
    }
}

#[cfg(target_os = "android")]
impl CredentialStore for KeyringStore {
    fn get(&self, uri: &str) -> Option<SmbCreds> {
        let uri = uri.to_owned();
        let out = android_am::with(move |env, am, _ctx| {
            let acc = android_am::find_account(env, am, &uri)?;
            let jpass = env
                .call_method(
                    am,
                    "getPassword",
                    "(Landroid/accounts/Account;)Ljava/lang/String;",
                    &[jni::objects::JValue::Object(&acc)],
                )
                .ok()?
                .l()
                .ok()?;
            if jpass.is_null() {
                return None;
            }
            let json: String = env
                .get_string(&jni::objects::JString::from(jpass))
                .ok()?
                .into();
            serde_json::from_str::<SmbCreds>(&json).ok()
        });
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(found = out.is_some(), user = ?out.as_ref().map(|c| &c.user), pass_len = out.as_ref().map_or(0, |c| c.password.len()), "AccountManager get");
        out
    }

    fn set(&self, uri: &str, creds: &SmbCreds) {
        let Ok(json) = serde_json::to_string(creds) else {
            return;
        };
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        let pass_len = creds.password.len();
        let uri = uri.to_owned();
        let res = android_am::with(move |env, am, _ctx| {
            let jpass = env.new_string(&json).ok()?;
            if let Some(acc) = android_am::find_account(env, am, &uri) {
                env.call_method(
                    am,
                    "setPassword",
                    "(Landroid/accounts/Account;Ljava/lang/String;)V",
                    &[
                        jni::objects::JValue::Object(&acc),
                        jni::objects::JValue::Object(&jpass),
                    ],
                )
                .ok()?;
                Some("setPassword")
            } else {
                let acc = android_am::new_account(env, &uri)?;
                let ok = env
                    .call_method(
                        am,
                        "addAccountExplicitly",
                        "(Landroid/accounts/Account;Ljava/lang/String;Landroid/os/Bundle;)Z",
                        &[
                            jni::objects::JValue::Object(&acc),
                            jni::objects::JValue::Object(&jpass),
                            jni::objects::JValue::Object(&jni::objects::JObject::null()),
                        ],
                    )
                    .ok()?
                    .z()
                    .ok()?;
                Some(if ok {
                    "addAccountExplicitly=true"
                } else {
                    "addAccountExplicitly=false"
                })
            }
        });
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(op = ?res, pass_len, "AccountManager set");
        let _ = &res;
    }

    fn delete(&self, uri: &str) {
        let uri = uri.to_owned();
        let _ = android_am::with(move |env, am, _ctx| {
            let acc = android_am::find_account(env, am, &uri)?;
            env.call_method(
                am,
                "removeAccountExplicitly",
                "(Landroid/accounts/Account;)Z",
                &[jni::objects::JValue::Object(&acc)],
            )
            .ok()?;
            Some(())
        });
    }
}

/// iOS: there is no store yet (a separate phase) — anonymous access works.
#[cfg(target_os = "ios")]
pub struct KeyringStore;

#[cfg(target_os = "ios")]
impl CredentialStore for KeyringStore {
    fn get(&self, _uri: &str) -> Option<SmbCreds> {
        None
    }
    fn set(&self, _uri: &str, _creds: &SmbCreds) {}
    fn delete(&self, _uri: &str) {}
}

/// The platform's store.
#[must_use]
pub const fn store() -> KeyringStore {
    KeyringStore
}
