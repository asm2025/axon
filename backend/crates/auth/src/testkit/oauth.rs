//! The OAuth endpoints of the test issuer: the device, authorization-code (PKCE) and refresh-token
//! grants. A client id must be present, and an authorization code is good only for the client id it
//! was issued to; the device and refresh grants take any.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use url::{Url, form_urlencoded};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{LIFETIME, State, TestIssuer, TokenBuilder, lock};
use crate::codes::hash_secret;

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// How long a device code lasts.
const DEVICE_LIFETIME: Duration = Duration::minutes(10);

const INVALID_REQUEST: &str = "invalid_request";
const INVALID_GRANT: &str = "invalid_grant";

/// The parameters of a form-encoded request.
type Form = HashMap<String, String>;

/// A grant that was accepted: whose tokens to issue, and the refresh token that goes with them.
struct Grant {
    subject: String,
    refresh_token: String,
}

/// What the grant endpoints remember.
#[derive(Default)]
pub(super) struct OAuth {
    devices: HashMap<String, Device>,
    /// How many more device polls answer `slow_down`.
    slow_downs: usize,
    codes: HashMap<String, AuthorizationCode>,
    /// Refresh tokens that can be used, with their subjects.
    refresh_live: HashMap<String, String>,
    refresh_spent: HashSet<String>,
    /// The refresh tokens that were presented and accepted, in order.
    refresh_accepted: Vec<String>,
    refresh_reuses: usize,
}

struct Device {
    user_code: String,
    issued: OffsetDateTime,
    /// Who approved it, once someone has.
    subject: Option<String>,
}

struct AuthorizationCode {
    subject: String,
    client_id: String,
    redirect_uri: String,
    /// The S256 challenge: the base64url of the SHA-256 of the verifier.
    challenge: String,
}

impl OAuth {
    fn start_device(&mut self, now: OffsetDateTime) -> (String, String) {
        let device_code = Uuid::now_v7().simple().to_string();
        let user_code = user_code();
        self.devices.insert(
            device_code.clone(),
            Device {
                user_code: user_code.clone(),
                issued: now,
                subject: None,
            },
        );
        (device_code, user_code)
    }

    /// Runs the grant `form` asks for; the error is the code of RFC 6749 section 5.2 or RFC 8628
    /// section 3.5.
    fn exchange(&mut self, form: &Form, now: OffsetDateTime) -> Result<Grant, &'static str> {
        match require(form, "grant_type")? {
            DEVICE_GRANT => self.device(form, now),
            "authorization_code" => self.code(form),
            "refresh_token" => self.refresh(form),
            _ => Err("unsupported_grant_type"),
        }
    }

    fn device(&mut self, form: &Form, now: OffsetDateTime) -> Result<Grant, &'static str> {
        require(form, "client_id")?;
        let code = require(form, "device_code")?;
        let device = self.devices.get(code).ok_or(INVALID_GRANT)?;
        if now - device.issued >= DEVICE_LIFETIME {
            return Err("expired_token");
        }
        if self.slow_downs > 0 {
            self.slow_downs -= 1;
            return Err("slow_down");
        }
        let subject = device.subject.clone().ok_or("authorization_pending")?;
        // The tokens are given once.
        self.devices.remove(code);
        Ok(self.grant(subject))
    }

    fn code(&mut self, form: &Form) -> Result<Grant, &'static str> {
        let client_id = require(form, "client_id")?;
        let code = require(form, "code")?;
        let redirect_uri = require(form, "redirect_uri")?;
        let verifier = require(form, "code_verifier")?;
        let entry = self.codes.get(code).ok_or(INVALID_GRANT)?;
        let proved =
            hash_secret(verifier).is_ok_and(|hash| URL_SAFE_NO_PAD.encode(hash) == entry.challenge);
        if !proved || entry.redirect_uri != redirect_uri || entry.client_id != client_id {
            return Err(INVALID_GRANT);
        }
        // A refused attempt leaves the code alone; only the exchange that succeeds spends it.
        let subject = entry.subject.clone();
        self.codes.remove(code);
        Ok(self.grant(subject))
    }

    fn refresh(&mut self, form: &Form) -> Result<Grant, &'static str> {
        let token = require(form, "refresh_token")?;
        let Some(subject) = self.refresh_live.remove(token) else {
            if self.refresh_spent.contains(token) {
                self.refresh_reuses += 1;
            }
            return Err(INVALID_GRANT);
        };
        self.refresh_spent.insert(token.to_owned());
        self.refresh_accepted.push(token.to_owned());
        Ok(self.grant(subject))
    }

    /// Accepts a grant for `subject`, with a new refresh token.
    fn grant(&mut self, subject: String) -> Grant {
        let refresh_token = Uuid::now_v7().simple().to_string();
        self.refresh_live
            .insert(refresh_token.clone(), subject.clone());
        Grant {
            subject,
            refresh_token,
        }
    }
}

/// Eight letters, A to Z.
fn user_code() -> String {
    // The last four bytes of a version 7 UUID are random.
    let (first, second) = (Uuid::now_v7(), Uuid::now_v7());
    [first, second]
        .iter()
        .flat_map(|uuid| uuid.as_bytes().iter().skip(12))
        .map(|byte| char::from(b'A' + byte % 26))
        .collect()
}

/// The value of parameter `name`, or `invalid_request`.
fn require<'a>(form: &'a Form, name: &str) -> Result<&'a str, &'static str> {
    form.get(name).map(String::as_str).ok_or(INVALID_REQUEST)
}

fn form_of(request: &Request) -> Form {
    form_urlencoded::parse(&request.body).into_owned().collect()
}

/// An error answer: `400` and `{"error": code}`.
fn error(code: &str) -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_json(json!({ "error": code }))
}

/// `response` marked as not to be stored, as RFC 6749 section 5.1 asks of every token response, the
/// error ones included (section 5.2 refers to the same headers).
fn no_store(response: ResponseTemplate) -> ResponseTemplate {
    response
        .insert_header("Cache-Control", "no-store")
        .insert_header("Pragma", "no-cache")
}

impl TestIssuer {
    /// Lets the device flow of `user_code` (the one `/device_authorization` returned) end in tokens
    /// for `subject`, as the user's approval at the verification page would. `false`, and nothing
    /// happens, for a user code that is unknown or whose flow has ended in tokens.
    #[must_use]
    pub fn approve_device(&self, user_code: &str, subject: &str) -> bool {
        let mut state = lock(&self.state);
        let device = state
            .oauth
            .devices
            .values_mut()
            .find(|device| device.user_code == user_code);
        device.is_some_and(|device| {
            device.subject = Some(subject.to_owned());
            true
        })
    }

    /// The next `times` polls of a device code answer `slow_down`, whatever its approval state. A
    /// code that is unknown or has expired never gets that far: it is refused first.
    pub fn slow_down_next(&self, times: usize) {
        lock(&self.state).oauth.slow_downs = times;
    }

    /// An authorization code for `subject`, as the browser step of the code flow would end in. The
    /// token endpoint wants the `redirect_uri` and `client_id` given here, and a verifier whose
    /// S256 challenge is `code_challenge`.
    #[must_use]
    pub fn authorization_code(
        &self,
        subject: &str,
        client_id: &str,
        redirect_uri: &str,
        code_challenge: &str,
    ) -> String {
        let code = Uuid::now_v7().simple().to_string();
        lock(&self.state).oauth.codes.insert(
            code.clone(),
            AuthorizationCode {
                subject: subject.to_owned(),
                client_id: client_id.to_owned(),
                redirect_uri: redirect_uri.to_owned(),
                challenge: code_challenge.to_owned(),
            },
        );
        code
    }

    /// The refresh tokens that were presented and accepted, in order.
    #[must_use]
    pub fn refresh_tokens_accepted(&self) -> Vec<String> {
        lock(&self.state).oauth.refresh_accepted.clone()
    }

    /// How many times a refresh token that had already been used was presented.
    #[must_use]
    pub fn refresh_reuse_attempts(&self) -> usize {
        lock(&self.state).oauth.refresh_reuses
    }
}

/// Serves `/device_authorization`, `/token`, `/revoke` and `/end_session` of the issuer at `issuer`.
pub(super) async fn mount(server: &MockServer, state: &Arc<Mutex<State>>, issuer: &str) {
    Mock::given(method("POST"))
        .and(path("/device_authorization"))
        .respond_with(DeviceAuthorization {
            state: Arc::clone(state),
            issuer: issuer.to_owned(),
        })
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(Token {
            state: Arc::clone(state),
            issuer: issuer.to_owned(),
        })
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .respond_with(Revoke {
            state: Arc::clone(state),
        })
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/end_session"))
        .respond_with(EndSession {
            state: Arc::clone(state),
        })
        .mount(server)
        .await;
}

/// `POST /device_authorization`.
struct DeviceAuthorization {
    state: Arc<Mutex<State>>,
    issuer: String,
}

impl Respond for DeviceAuthorization {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        if require(&form_of(request), "client_id").is_err() {
            return error(INVALID_REQUEST);
        }
        let (device_code, user_code) = lock(&self.state)
            .oauth
            .start_device(OffsetDateTime::now_utc());
        let uri = format!("{}/device", self.issuer);
        ResponseTemplate::new(200).set_body_json(json!({
            "device_code": device_code,
            "user_code": user_code,
            "verification_uri": uri,
            "verification_uri_complete": format!("{uri}?user_code={user_code}"),
            "expires_in": DEVICE_LIFETIME.whole_seconds(),
            "interval": 1,
        }))
    }
}

/// `POST /token`.
struct Token {
    state: Arc<Mutex<State>>,
    issuer: String,
}

impl Respond for Token {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        // The access token is stamped with the wall clock, the clock of its real consumer.
        let now = OffsetDateTime::now_utc();
        let (outcome, keys) = {
            let mut state = lock(&self.state);
            (
                state.oauth.exchange(&form_of(request), now),
                Arc::clone(&state.keys),
            )
        };
        let grant = match outcome {
            Ok(grant) => grant,
            Err(code) => return no_store(error(code)),
        };
        // The grant is spent by now: the subject to sign for is known only once the grant has been
        // accepted, so the signing cannot come first. A failure to sign (the kit's own keys could
        // not sign, which no test provokes) therefore leaves the code or refresh token used up.
        // A responder cannot return an error, and the test kit does not panic.
        let Ok(access_token) = TokenBuilder::new(keys, self.issuer.clone(), &grant.subject)
            .at(now)
            .sign()
        else {
            return no_store(ResponseTemplate::new(500));
        };
        let body: Value = json!({
            "access_token": access_token,
            "token_type": "Bearer",
            "expires_in": LIFETIME.whole_seconds(),
            "refresh_token": grant.refresh_token,
        });
        no_store(ResponseTemplate::new(200).set_body_json(body))
    }
}

/// `POST /revoke` (RFC 7009).
struct Revoke {
    state: Arc<Mutex<State>>,
}

impl Respond for Revoke {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let form = form_of(request);
        if require(&form, "client_id").is_err() {
            return error(INVALID_REQUEST);
        }
        let Ok(token) = require(&form, "token") else {
            return error(INVALID_REQUEST);
        };
        let mut state = lock(&self.state);
        if state.revocation_failing {
            return ResponseTemplate::new(500);
        }
        let live = state.oauth.refresh_live.remove(token).is_some();
        if live {
            state.oauth.refresh_spent.insert(token.to_owned());
        }
        state.revoked_tokens.push(token.to_owned());
        ResponseTemplate::new(200)
    }
}

/// `GET /end_session`.
struct EndSession {
    state: Arc<Mutex<State>>,
}

impl Respond for EndSession {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let params: BTreeMap<String, String> = request
            .url
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        lock(&self.state).end_session_requests.push(params.clone());
        let Some(redirect) = params.get("post_logout_redirect_uri") else {
            return ResponseTemplate::new(200);
        };
        let Ok(mut target) = Url::parse(redirect) else {
            return ResponseTemplate::new(400);
        };
        if let Some(state) = params.get("state") {
            target.query_pairs_mut().append_pair("state", state);
        }
        ResponseTemplate::new(302).insert_header("Location", target.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> Form {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_device_code_expires_after_ten_minutes_of_wall_time() {
        let mut oauth = OAuth::default();
        let now = OffsetDateTime::now_utc();
        let (device_code, _) = oauth.start_device(now);
        let poll = form(&[
            ("grant_type", DEVICE_GRANT),
            ("client_id", "axon-test-cli"),
            ("device_code", &device_code),
        ]);

        let just_before = now + Duration::seconds(599);
        assert!(matches!(
            oauth.exchange(&poll, just_before),
            Err("authorization_pending")
        ));
        let at_expiry = now + Duration::seconds(600);
        assert!(matches!(
            oauth.exchange(&poll, at_expiry),
            Err("expired_token")
        ));
    }

    #[test]
    fn user_codes_are_eight_capital_letters() {
        for _ in 0..50 {
            let code = user_code();
            assert_eq!(code.len(), 8, "{code}");
            assert!(code.bytes().all(|byte| byte.is_ascii_uppercase()), "{code}");
        }
    }
}
