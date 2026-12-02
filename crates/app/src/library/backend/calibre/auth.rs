//! HTTP challenge handling delegated to the permissively licensed `http-auth` crate.

use super::error::Error;
use crate::library::creds::calibre::Credentials;
use http_auth::{BasicClient, ChallengeParser, DigestClient, PasswordClient, PasswordParams};
use reqwest::{header, Method, RequestBuilder, Url};

pub(super) struct Authentication(PasswordClient);

impl Authentication {
    pub(super) fn challenge(
        headers: &header::HeaderMap,
        previous: Option<&Self>,
    ) -> Result<Self, Error> {
        let mut digest = None;
        let mut basic = None;
        for value in headers.get_all(header::WWW_AUTHENTICATE) {
            if value.len() > 8192 {
                return Err(Error::AuthProtocol);
            }
            let value = value.to_str().map_err(|_| Error::AuthProtocol)?;
            // The library parses quoted commas and combined/multiple challenge lists.
            for challenge in ChallengeParser::new(value) {
                let challenge = challenge.map_err(|_| Error::AuthProtocol)?;
                if challenge.scheme.eq_ignore_ascii_case("Digest") && digest.is_none() {
                    digest =
                        Some(DigestClient::try_from(&challenge).map_err(|_| Error::AuthProtocol)?);
                } else if challenge.scheme.eq_ignore_ascii_case("Basic") && basic.is_none() {
                    basic =
                        Some(BasicClient::try_from(&challenge).map_err(|_| Error::AuthProtocol)?);
                }
            }
        }
        let client = match (digest, basic) {
            (Some(digest), _) => PasswordClient::Digest(digest),
            (None, Some(basic)) => PasswordClient::Basic(basic),
            (None, None) => return Err(Error::AuthProtocol),
        };
        if previous.is_some()
            && !matches!(&client, PasswordClient::Digest(digest) if digest.stale())
        {
            return Err(Error::Authentication);
        }
        Ok(Self(client))
    }

    pub(super) fn apply(
        &mut self,
        request: RequestBuilder,
        url: &Url,
        creds: &Credentials,
        method: &Method,
    ) -> Result<RequestBuilder, Error> {
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        let parameters = PasswordParams {
            username: &creds.user,
            password: &creds.password,
            uri: &target,
            method: method.as_str(),
            body: Some(&[]),
        };
        // The library owns hashing, cnonce generation, quoting and mutable nonce counts.
        let answer = self
            .0
            .respond(&parameters)
            .map_err(|_| Error::AuthProtocol)?;
        let mut value = header::HeaderValue::from_str(&answer).map_err(|_| Error::AuthProtocol)?;
        value.set_sensitive(true);
        Ok(request.header(header::AUTHORIZATION, value))
    }
}
