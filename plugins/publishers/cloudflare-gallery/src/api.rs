//! Talking to Cloudflare's API, and saying plainly what went wrong.
//!
//! Every request goes through Keevoro (`http.send`), to
//! `api.cloudflare.com` only. The person's API token is added by Keevoro
//! after the request leaves this plugin, so it is never seen here. The
//! one-hour upload tokens Cloudflare hands out while files are uploaded
//! are not the person's: this plugin sends those itself.
//!
//! Every endpoint used, and the documentation page it came from, is listed
//! in `docs/gallery-cloudflare.md`.

use crate::keevoro::publisher::http::{self, Header, HttpError, Method, Request};
use crate::keevoro::publisher::secrets::Attach;
use crate::keevoro::publisher::types::{Failure, FailureKind};
use serde_json::Value;

pub const API: &str = "https://api.cloudflare.com/client/v4";

/// A failure with a sentence for the person.
pub fn fail(kind: FailureKind, message: impl Into<String>) -> Failure {
    Failure {
        kind,
        message: message.into(),
    }
}

/// One call to Cloudflare, described well enough to explain its failure.
pub struct Call<'a> {
    pub method: Method,
    pub url: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// What it does, in a few words, such as "upload the gallery's Worker".
    pub doing: &'a str,
    /// The token permission it needs, as Cloudflare's token page names it.
    pub permission: &'a str,
    /// `None` sends the person's token; `Some` sends this upload token.
    pub upload_token: Option<String>,
    /// Extra headers, such as which jurisdiction a bucket is in.
    pub headers: Vec<(String, String)>,
}

impl<'a> Call<'a> {
    pub fn new(method: Method, url: String, doing: &'a str, permission: &'a str) -> Call<'a> {
        Call {
            method,
            url,
            content_type: None,
            body: Vec::new(),
            doing,
            permission,
            upload_token: None,
            headers: Vec::new(),
        }
    }

    pub fn json(mut self, value: &Value) -> Call<'a> {
        self.content_type = Some("application/json".into());
        self.body = serde_json::to_vec(value).unwrap_or_default();
        self
    }

    pub fn body(mut self, content_type: String, body: Vec<u8>) -> Call<'a> {
        self.content_type = Some(content_type);
        self.body = body;
        self
    }
}

/// What Cloudflare answered: its status and, when it sent one, its
/// envelope (`success`, `errors`, `result`).
pub struct Answer {
    pub status: u16,
    pub json: Value,
}

impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status) && self.json.get("success").and_then(Value::as_bool) != Some(false)
    }

    pub fn result(&self) -> &Value {
        self.json.get("result").unwrap_or(&Value::Null)
    }

    /// Cloudflare's error codes, as numbers.
    pub fn codes(&self) -> Vec<u64> {
        self.errors()
            .iter()
            .filter_map(|e| e.get("code").and_then(Value::as_u64))
            .collect()
    }

    fn errors(&self) -> Vec<Value> {
        self.json
            .get("errors")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    /// Cloudflare's own words, kept short and on one line.
    pub fn said(&self) -> String {
        let words: Vec<String> = self
            .errors()
            .iter()
            .filter_map(|e| {
                let message = e.get("message").and_then(Value::as_str)?;
                let code = e.get("code").and_then(Value::as_u64);
                Some(match code {
                    Some(code) => format!("{message} (code {code})"),
                    None => message.to_string(),
                })
            })
            .collect();
        let text: String = words.join("; ").chars().filter(|c| !c.is_control()).take(120).collect();
        if text.is_empty() {
            format!("it answered {}", self.status)
        } else {
            text
        }
    }
}

/// Sends one call and reads the answer, or says why it could not.
pub fn send(call: Call<'_>) -> Result<Answer, Failure> {
    let mut headers = Vec::new();
    if let Some(kind) = &call.content_type {
        headers.push(Header {
            name: "content-type".into(),
            value: kind.clone(),
        });
    }
    headers.push(Header {
        name: "accept".into(),
        value: "application/json".into(),
    });
    for (name, value) in &call.headers {
        headers.push(Header {
            name: name.clone(),
            value: value.clone(),
        });
    }
    let key = match &call.upload_token {
        Some(token) => {
            headers.push(Header {
                name: "authorization".into(),
                value: format!("Bearer {token}"),
            });
            None
        }
        None => Some(Attach {
            name: "token".into(),
            header: "authorization".into(),
            prefix: "Bearer ".into(),
        }),
    };
    let request = Request {
        method: call.method,
        url: call.url.clone(),
        headers,
        body: call.body,
        key,
    };
    let response = http::send(&request).map_err(|e| match e {
        HttpError::Unreachable(why) => fail(
            FailureKind::Unreachable,
            format!("Cloudflare couldn't be reached to {}: {why}", call.doing),
        ),
        HttpError::Refused(why) => fail(
            FailureKind::PluginFault,
            format!("Keevoro wouldn't send the request to {}: {why}", call.doing),
        ),
        HttpError::Cancelled => fail(
            FailureKind::PluginFault,
            "Stopped, as you asked. Nothing more was changed.",
        ),
    })?;
    let json = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    Ok(Answer {
        status: response.status,
        json,
    })
}

/// Cloudflare's codes for a token it does not accept at all: "Invalid
/// request headers", "Authentication error", "Invalid access token" and
/// "Unauthorized to access requested resource".
const TOKEN_CODES: &[u64] = &[6003, 10000, 9106, 9109];

/// Cloudflare's codes for an address it cannot route, which for these
/// calls means the account ID in it is not one Cloudflare knows: "No route
/// for that URI" and "Could not route to ...".
const ACCOUNT_CODES: &[u64] = &[7000, 7003];

/// The plain sentence for a call that did not work.
pub fn explain(answer: &Answer, doing: &str, permission: &str) -> Failure {
    let codes = answer.codes();
    if answer.status == 401 || answer.status == 403 || codes.iter().any(|c| TOKEN_CODES.contains(c)) {
        return fail(
            FailureKind::KeyRefused,
            format!(
                "Cloudflare refused your API token when Keevoro tried to {doing}. Check the token is right, was made for \
                 this account, and has the \"{permission}\" permission. Cloudflare said: {}.",
                answer.said()
            ),
        );
    }
    if codes.iter().any(|c| ACCOUNT_CODES.contains(c)) {
        return fail(
            FailureKind::ServiceRefused,
            "Cloudflare doesn't recognise that account ID. Copy it again from the Cloudflare dashboard: it is 32 letters \
             and numbers, shown on your account's home page.",
        );
    }
    if answer.status == 429 {
        return fail(
            FailureKind::ServiceRefused,
            "Cloudflare asked Keevoro to slow down. Please wait a few minutes, then try again.",
        );
    }
    if answer.status >= 500 {
        return fail(
            FailureKind::Unreachable,
            format!(
                "Cloudflare had a problem of its own when Keevoro tried to {doing}. Please try again later. It said: {}.",
                answer.said()
            ),
        );
    }
    let said = answer.said();
    if said.to_ascii_lowercase().contains("limit") || said.to_ascii_lowercase().contains("exceed") {
        return fail(
            FailureKind::ServiceRefused,
            format!(
                "Cloudflare said this goes beyond what your plan allows, when Keevoro tried to {doing}. It said: {said}."
            ),
        );
    }
    fail(
        FailureKind::ServiceRefused,
        format!("Cloudflare said no when Keevoro tried to {doing}. It said: {said}."),
    )
}

/// Sends a call and gives its answer only if it worked.
pub fn expect(call: Call<'_>) -> Result<Answer, Failure> {
    let doing = call.doing.to_string();
    let permission = call.permission.to_string();
    let answer = send(call)?;
    if answer.ok() {
        Ok(answer)
    } else {
        Err(explain(&answer, &doing, &permission))
    }
}
