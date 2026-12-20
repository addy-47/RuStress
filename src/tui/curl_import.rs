//! Direct cURL paste import (L4-T1).
//!
//! Parses one shell-style cURL command into request fields using `shlex`.
//! Header, cookie, and auth values are credentials: nothing in this module
//! logs or echoes them in errors or summaries.

use indexmap::IndexMap;
use reqwest::header::HeaderName;

use crate::core::config::redact_url_userinfo;

/// Request fields extracted from a cURL command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurlRequest {
    pub url: String,
    pub method: String,
    pub headers: IndexMap<String, String>,
    pub body: Option<String>,
    pub insecure: bool,
    pub http2: bool,
}

/// Flags that consume a following value but have no form field of their own.
/// They are skipped so their values are never mistaken for the URL.
const VALUE_FLAGS: &[&str] = &[
    "-o",
    "--output",
    "-m",
    "--max-time",
    "--connect-timeout",
    "-w",
    "--write-out",
    "-x",
    "--proxy",
    "--cacert",
    "--cert",
    "--key",
    "-T",
    "--upload-file",
    "-F",
    "--form",
    "--form-string",
    "--resolve",
    "--retry",
    "--retry-delay",
    "--retry-max-time",
    "--interface",
    "--limit-rate",
    "--dns-servers",
    "--connect-to",
];

/// True when `text` starts with a `curl` command word.
pub fn is_curl_command(text: &str) -> bool {
    let trimmed = text.trim_start();
    match trimmed.split_once(char::is_whitespace) {
        Some((word, _rest)) => word == "curl",
        None => trimmed == "curl",
    }
}

/// Join backslash-newline line continuations into one logical line.
fn join_continuations(text: &str) -> String {
    text.replace("\\\r\n", " ").replace("\\\n", " ")
}

fn take_value(
    args: &[String],
    index: &mut usize,
    flag: &str,
    inline: Option<&str>,
) -> Result<String, String> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    match args.get(*index) {
        Some(value) => {
            *index += 1;
            Ok(value.clone())
        }
        None => Err(format!("cURL import: {flag} needs a value")),
    }
}

/// Parse one cURL command. Errors name the flag or rule, never a value.
pub fn parse_curl(text: &str) -> Result<CurlRequest, String> {
    let joined = join_continuations(text);
    let args = shlex::split(&joined).ok_or_else(|| "cURL import: unbalanced quote".to_string())?;
    if args.first().map(String::as_str) != Some("curl") {
        return Err("cURL import: text must start with curl".to_string());
    }

    let mut url: Option<String> = None;
    let mut method: Option<String> = None;
    let mut headers: IndexMap<String, String> = IndexMap::new();
    let mut data: Vec<String> = Vec::new();
    let mut cookies: Vec<String> = Vec::new();
    let mut user: Option<String> = None;
    let mut insecure = false;
    let mut http2 = false;

    let mut i = 1;
    while i < args.len() {
        let arg = args[i].clone();
        i += 1;
        if arg == "--" {
            if let Some(positional) = args.get(i)
                && url.is_none()
            {
                url = Some(positional.clone());
            }
            break;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_string(), Some(value.to_string()))
            }
            _ => (arg.clone(), None),
        };
        let inline_ref = inline.as_deref();
        match flag.as_str() {
            "-X" | "--request" => {
                method = Some(take_value(&args, &mut i, &flag, inline_ref)?.to_ascii_uppercase());
            }
            "-H" | "--header" => {
                let raw = take_value(&args, &mut i, &flag, inline_ref)?;
                let Some((name, value)) = raw.split_once(':') else {
                    return Err("cURL import: header must be 'Key: Value'".to_string());
                };
                let name = name.trim();
                if HeaderName::from_bytes(name.as_bytes()).is_err() {
                    return Err("cURL import: invalid header name".to_string());
                }
                headers.insert(name.to_string(), value.trim().to_string());
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => {
                data.push(take_value(&args, &mut i, &flag, inline_ref)?);
            }
            "-b" | "--cookie" => {
                cookies.push(take_value(&args, &mut i, &flag, inline_ref)?);
            }
            "-u" | "--user" => {
                user = Some(take_value(&args, &mut i, &flag, inline_ref)?);
            }
            "-k" | "--insecure" => insecure = true,
            "--http2" | "--http2-prior-knowledge" => http2 = true,
            "-A" | "--user-agent" => {
                let value = take_value(&args, &mut i, &flag, inline_ref)?;
                headers.entry("User-Agent".to_string()).or_insert(value);
            }
            "-e" | "--referer" => {
                let value = take_value(&args, &mut i, &flag, inline_ref)?;
                headers.entry("Referer".to_string()).or_insert(value);
            }
            "--url" => {
                url = Some(take_value(&args, &mut i, &flag, inline_ref)?);
            }
            other if other.starts_with('-') => {
                if VALUE_FLAGS.contains(&other) {
                    let _skipped = take_value(&args, &mut i, &flag, inline_ref)?;
                }
            }
            positional => {
                if url.is_none() {
                    url = Some(positional.to_string());
                }
            }
        }
    }

    let Some(mut url) = url else {
        return Err("cURL import: no URL found".to_string());
    };
    if !url.contains("://") {
        url = format!("http://{url}");
    }

    if !cookies.is_empty() {
        let joined_cookies = cookies.join("; ");
        match headers.get_mut("Cookie") {
            Some(existing) => {
                existing.push_str("; ");
                existing.push_str(&joined_cookies);
            }
            None => {
                headers.insert("Cookie".to_string(), joined_cookies);
            }
        }
    }

    if let Some(user) = user {
        let (name, password) = match user.split_once(':') {
            Some((name, password)) => (name, password),
            None => (user.as_str(), ""),
        };
        let token = base64(format!("{name}:{password}").as_bytes());
        headers
            .entry("Authorization".to_string())
            .or_insert_with(|| format!("Basic {token}"));
    }

    let body = if data.is_empty() {
        None
    } else {
        Some(data.join("&"))
    };
    let method = match method {
        Some(method) => method,
        None if body.is_some() => "POST".to_string(),
        None => "GET".to_string(),
    };

    Ok(CurlRequest {
        url,
        method,
        headers,
        body,
        insecure,
        http2,
    })
}

/// One-line import summary for the status toast. Never includes a header,
/// cookie, or auth value, and strips URL userinfo.
pub fn summarize(request: &CurlRequest) -> String {
    let redacted = redact_url_userinfo(&request.url);
    let path = match redacted.split_once("://") {
        Some((_scheme, rest)) => match rest.find('/') {
            // Query and fragment can carry credentials (`?api_key=...`):
            // the toast shows the path only.
            Some(slash) => rest[slash..].split(['?', '#']).next().unwrap_or("/"),
            None => "/",
        },
        None => redacted
            .split(['?', '#'])
            .next()
            .unwrap_or(redacted.as_str()),
    };
    let count = request.headers.len();
    let noun = if count == 1 { "header" } else { "headers" };
    format!(
        "Imported cURL: {} {} · {} {noun}",
        request.method, path, count
    )
}

/// Standard base64 (RFC 4648) without padding-free variants.
fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_multiline_curl_with_headers_and_data() {
        let cmd = "curl -X POST 'http://127.0.0.1:9/v1/orders' \\\n  -H 'Content-Type: application/json' \\\n  -H 'X-Trace: 42' \\\n  -d '{\"a\":1}'";
        let request = parse_curl(cmd).expect("valid curl");
        assert_eq!(request.url, "http://127.0.0.1:9/v1/orders");
        assert_eq!(request.method, "POST");
        assert_eq!(request.headers.len(), 2);
        assert_eq!(
            request.headers.get("Content-Type").map(String::as_str),
            Some("application/json")
        );
        assert_eq!(request.body.as_deref(), Some("{\"a\":1}"));
        assert!(!request.insecure);
        assert!(!request.http2);
    }

    #[test]
    fn data_infers_post_and_explicit_method_wins() {
        let inferred = parse_curl("curl http://127.0.0.1:9/x -d a=b").expect("valid");
        assert_eq!(inferred.method, "POST");
        assert_eq!(inferred.body.as_deref(), Some("a=b"));

        let explicit = parse_curl("curl -X PUT http://127.0.0.1:9/x -d a=b").expect("valid");
        assert_eq!(explicit.method, "PUT");
    }

    #[test]
    fn basic_auth_is_encoded_and_never_summarized() {
        let request = parse_curl("curl -u alice:secret http://127.0.0.1:9/x").expect("valid");
        let auth = request
            .headers
            .get("Authorization")
            .expect("basic auth header");
        assert_eq!(auth, "Basic YWxpY2U6c2VjcmV0");
        let summary = summarize(&request);
        assert!(!summary.contains("secret"), "{summary}");
        assert!(!summary.contains("alice"), "{summary}");
        assert!(!summary.contains("Basic"), "{summary}");
    }

    #[test]
    fn cookies_merge_into_one_header() {
        let request = parse_curl("curl -b 'a=1' -b 'b=2' http://127.0.0.1:9/x").expect("valid");
        assert_eq!(
            request.headers.get("Cookie").map(String::as_str),
            Some("a=1; b=2")
        );
    }

    #[test]
    fn insecure_and_http2_flags_are_captured() {
        let request = parse_curl("curl -k --http2 https://127.0.0.1:9/x").expect("valid");
        assert!(request.insecure);
        assert!(request.http2);
    }

    #[test]
    fn scheme_less_urls_gain_http_and_unknown_value_flags_do_not_become_the_url() {
        let request = parse_curl("curl -o out.json --max-time 5 example.test/x").expect("valid");
        assert_eq!(request.url, "http://example.test/x");
    }

    #[test]
    fn malformed_input_is_rejected_without_echoing_values() {
        let unbalanced = parse_curl("curl 'http://x -H 'Authorization: Bearer TOPSECRET'")
            .expect_err("unbalanced quote");
        assert!(!unbalanced.contains("TOPSECRET"), "{unbalanced}");

        let no_url = parse_curl("curl -H 'Authorization: Bearer TOPSECRET'").expect_err("no url");
        assert!(!no_url.contains("TOPSECRET"), "{no_url}");

        let bad_header = parse_curl("curl http://x -H 'Authorization Bearer TOPSECRET'")
            .expect_err("bad header");
        assert!(!bad_header.contains("TOPSECRET"), "{bad_header}");
    }

    #[test]
    fn summary_names_method_and_path_only() {
        let request = parse_curl(
            "curl -X POST 'https://user:pass@example.test/v1/orders?q=1' -H 'Authorization: Bearer SECRET'",
        )
        .expect("valid");
        let summary = summarize(&request);
        assert_eq!(summary, "Imported cURL: POST /v1/orders · 1 header");
        assert!(!summary.contains("SECRET"));
        assert!(!summary.contains("user"));
        assert!(!summary.contains("pass"));
        assert!(
            !summary.contains("q=1"),
            "query strings can carry credentials"
        );

        let query_secret =
            parse_curl("curl 'https://example.test/x?api_key=TOPSECRET'").expect("valid");
        let summary = summarize(&query_secret);
        assert_eq!(summary, "Imported cURL: GET /x · 0 headers");
        assert!(!summary.contains("TOPSECRET"));
    }

    #[test]
    fn is_curl_command_accepts_leading_space_and_rejects_other_words() {
        assert!(is_curl_command("  curl http://x"));
        assert!(is_curl_command("curl"));
        assert!(!is_curl_command("curly http://x"));
        assert!(!is_curl_command("wget http://x"));
    }
}
