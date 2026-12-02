use std::fmt;

use md5::{Digest, Md5};
use nd_pdk::host::http::{self, HTTPRequest, HTTPResponse};
use serde::{de::DeserializeOwned, Deserialize};
use url::form_urlencoded;

use crate::config::{self, API_BASE, API_KEY, API_SECRET, LB_BASE, USER_AGENT};

#[derive(Debug)]
pub enum AppError {
    Remote { code: i32, retry_after: i64 },
    Transport,
    NotFound,
    Message(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Remote { code, .. } => write!(f, "Sonosphere request failed ({code})"),
            AppError::Transport => write!(f, "Could not reach Sonosphere"),
            AppError::NotFound => write!(f, "Sonosphere has no metadata for this item"),
            AppError::Message(message) => write!(f, "{message}"),
        }
    }
}

impl AppError {
    pub fn is_auth_error(&self) -> bool {
        matches!(
            self,
            Self::Remote {
                code: 4 | 9 | 14 | 401 | 403,
                ..
            }
        )
    }

    fn retry_delay(&self) -> Option<i64> {
        match self {
            Self::Transport => Some(0),
            Self::Remote {
                code: 11 | 16 | 29 | 429 | 500..=599,
                retry_after,
            } => Some(*retry_after),
            _ => None,
        }
    }
}

impl std::error::Error for AppError {}

fn header_value(headers: &std::collections::HashMap<String, String>, wanted: &str) -> Option<i64> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(wanted))
        .and_then(|(_, value)| value.trim().parse::<i64>().ok())
        .filter(|seconds| *seconds > 0)
        .map(|seconds| seconds.min(3600))
}

pub fn retry_after(headers: &std::collections::HashMap<String, String>) -> i64 {
    header_value(headers, "Retry-After")
        .or_else(|| header_value(headers, "X-RateLimit-Reset-In"))
        .unwrap_or(0)
}

pub fn send(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<Vec<u8>>,
) -> Result<HTTPResponse, AppError> {
    let mut request = HTTPRequest {
        method: method.to_string(),
        url: url.to_string(),
        timeout_ms: 10000,
        ..Default::default()
    };
    request
        .headers
        .insert("User-Agent".to_string(), USER_AGENT.to_string());
    for (key, value) in headers {
        request
            .headers
            .insert((*key).to_string(), (*value).to_string());
    }
    if let Some(body) = body {
        request.body = body;
    }
    http::send(request)
        .map_err(|_| AppError::Transport)?
        .ok_or(AppError::Transport)
}

fn check_status(response: &HTTPResponse) -> Result<(), AppError> {
    let code = response.status_code;
    if code != 200 {
        return Err(remote_error(response, code));
    }
    Ok(())
}

fn remote_error(response: &HTTPResponse, code: i32) -> AppError {
    AppError::Remote {
        code,
        retry_after: retry_after(&response.headers),
    }
}

#[derive(Deserialize)]
struct LastFmStatus {
    error: Option<i32>,
}

fn lastfm_status(response: &HTTPResponse) -> Result<Option<i32>, AppError> {
    check_status(response)?;
    Ok(parse_response::<LastFmStatus>(&response.body)?.and_then(|status| status.error))
}

pub fn parse_response<T: DeserializeOwned>(body: &[u8]) -> Result<Option<T>, AppError> {
    if body.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(body)
        .map_err(|err| AppError::Message(format!("invalid Sonosphere response: {err}")))
}

pub fn lastfm_read(method: &str, params: &[(&str, &str)]) -> Result<Vec<u8>, AppError> {
    let mut url = url::Url::parse(API_BASE).expect("valid API URL");
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("method", method);
        query.append_pair("format", "json");
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    let response = send("GET", url.as_str(), &[], None)?;
    match lastfm_status(&response)? {
        Some(6) => Err(AppError::NotFound),
        Some(0) | None => Ok(response.body),
        Some(code) => Err(remote_error(&response, code)),
    }
}

/// Builds the MD5 input: sorted `name + value` pairs plus the shared secret.
/// `format` and `callback` are excluded by the Last.fm 2.0 protocol.
pub fn signature_input(params: &[(String, String)], secret: &str) -> String {
    let mut sorted: Vec<&(String, String)> = params
        .iter()
        .filter(|(key, _)| key != "format" && key != "callback" && key != "api_sig")
        .collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut input = String::new();
    for (key, value) in sorted {
        input.push_str(key);
        input.push_str(value);
    }
    input.push_str(secret);
    input
}

pub fn sign(params: &mut Vec<(String, String)>, secret: &str) {
    let digest = Md5::digest(signature_input(params, secret).as_bytes());
    let signature = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    params.push(("api_sig".to_string(), signature));
}

pub fn form_encode(params: &[(String, String)]) -> Vec<u8> {
    let mut form = form_urlencoded::Serializer::new(String::new());
    for (key, value) in params {
        form.append_pair(key, value);
    }
    form.finish().into_bytes()
}

pub fn api_credentials() -> Result<(String, String), AppError> {
    let key = config::config_string(API_KEY);
    let secret = config::config_string(API_SECRET);
    if key.is_empty() || secret.is_empty() {
        return Err(AppError::Message(
            "api_key and api_secret are required for password scrobbling".to_string(),
        ));
    }
    Ok((key, secret))
}

pub fn lastfm_write(params: &[(String, String)]) -> Result<Vec<u8>, AppError> {
    let mut form = params.to_vec();
    form.push(("format".to_string(), "json".to_string()));
    let response = send(
        "POST",
        API_BASE,
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(form_encode(&form)),
    )?;
    if let Some(code) = lastfm_status(&response)?.filter(|code| *code != 0) {
        return Err(remote_error(&response, code));
    }
    Ok(response.body)
}

#[derive(Deserialize)]
pub struct ListenResponse {
    code: Option<i32>,
    pub valid: Option<bool>,
}

pub fn listen_request(
    path: &str,
    method: &str,
    token: &str,
    body: Option<Vec<u8>>,
) -> Result<ListenResponse, AppError> {
    let url = format!("{LB_BASE}{path}");
    let authorization = format!("Token {token}");
    let headers = [
        ("Content-Type", "application/json"),
        ("Authorization", authorization.as_str()),
    ];
    let response = send(method, &url, &headers, body)?;
    check_listen_response(&response)
}

fn check_listen_response(response: &HTTPResponse) -> Result<ListenResponse, AppError> {
    check_status(response)?;
    let result: ListenResponse = serde_json::from_slice(&response.body)
        .map_err(|err| AppError::Message(format!("invalid Sonosphere response: {err}")))?;
    if let Some(code) = result.code.filter(|code| !matches!(code, 0 | 200)) {
        return Err(remote_error(response, code));
    }
    Ok(result)
}

fn retry_token(base: &str, seconds: i64) -> String {
    if seconds > 0 && base.ends_with(')') {
        format!("{}:{})", &base[..base.len() - 1], seconds.min(3600))
    } else {
        base.to_string()
    }
}

impl From<AppError> for nd_pdk::scrobbler::Error {
    fn from(err: AppError) -> Self {
        scrobbler_error(err)
    }
}

impl From<AppError> for nd_pdk::metadata::Error {
    fn from(err: AppError) -> Self {
        metadata_error(err)
    }
}

pub fn scrobbler_error(err: AppError) -> nd_pdk::scrobbler::Error {
    use nd_pdk::scrobbler::{
        Error, SCROBBLER_ERROR_NOT_AUTHORIZED, SCROBBLER_ERROR_RETRY_LATER,
        SCROBBLER_ERROR_UNRECOVERABLE,
    };
    if err.is_auth_error() {
        Error::new(SCROBBLER_ERROR_NOT_AUTHORIZED)
    } else if let Some(delay) = err.retry_delay() {
        Error::new(retry_token(SCROBBLER_ERROR_RETRY_LATER, delay))
    } else {
        Error::new(SCROBBLER_ERROR_UNRECOVERABLE)
    }
}

pub fn metadata_error(err: AppError) -> nd_pdk::metadata::Error {
    use nd_pdk::metadata::{Error, METADATA_AGENT_ERROR_RETRY_LATER};
    if let Some(delay) = err.retry_delay() {
        Error::new(retry_token(METADATA_AGENT_ERROR_RETRY_LATER, delay))
    } else {
        Error::new(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(values: &[(&str, &str)]) -> Vec<(String, String)> {
        values
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn signature_sorts_keys_and_excludes_format_and_callback() {
        let values = params(&[
            ("track", "Song"),
            ("format", "json"),
            ("callback", "cb"),
            ("artist", "Artist"),
            ("api_key", "key"),
        ]);
        assert_eq!(
            signature_input(&values, "secret"),
            "api_keykeyartistArtisttrackSongsecret"
        );
    }

    #[test]
    fn form_encoding_escapes_spaces_and_ampersands() {
        let encoded = String::from_utf8(form_encode(&params(&[("artist", "A & B")]))).unwrap();
        assert_eq!(encoded, "artist=A+%26+B");
    }

    #[test]
    fn retry_errors_carry_the_host_delay() {
        let error = scrobbler_error(AppError::Remote {
            code: 429,
            retry_after: 12,
        });
        assert_eq!(error.message, "scrobbler(retry_later:12)");
    }

    #[test]
    fn auth_errors_are_reported_as_not_authorized() {
        let error = scrobbler_error(AppError::Remote {
            code: 401,
            retry_after: 0,
        });
        assert_eq!(error.message, "scrobbler(not_authorized)");
    }

    #[test]
    fn lastfm_rate_limit_inside_a_successful_http_response_preserves_delay() {
        let response = HTTPResponse {
            status_code: 200,
            headers: [("retry-after".to_string(), "12".to_string())].into(),
            body: br#"{"error":29,"message":"Rate limit exceeded"}"#.to_vec(),
        };
        let code = lastfm_status(&response).unwrap().unwrap();
        let error = metadata_error(remote_error(&response, code));
        assert_eq!(error.message, "agent(retry_later:12)");
    }

    #[test]
    fn transport_failures_are_retryable() {
        assert_eq!(
            scrobbler_error(AppError::Transport).message,
            "scrobbler(retry_later)"
        );
    }

    #[test]
    fn listenbrainz_distinguishes_explicit_auth_results_from_errors() {
        for (body, expected) in [
            (r#"{"code":200,"valid":true}"#, Some(true)),
            (r#"{"code":200,"valid":false}"#, Some(false)),
            (r#"{"status":"ok"}"#, None),
        ] {
            let response = HTTPResponse {
                status_code: 200,
                body: body.as_bytes().to_vec(),
                ..Default::default()
            };
            assert_eq!(check_listen_response(&response).unwrap().valid, expected);
        }

        assert!(matches!(
            check_listen_response(&HTTPResponse {
                status_code: 200,
                body: br#"{"code":429}"#.to_vec(),
                ..Default::default()
            }),
            Err(AppError::Remote { code: 429, .. })
        ));
    }
}
