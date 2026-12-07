use std::{
    io::Write,
    process::{Command, Stdio},
};

use super::{Language, Translation, TranslationBackend};

const CLOUD_ENDPOINT: &str = "https://translation.googleapis.com/language/translate/v2";
const FREE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

#[derive(PartialEq, Eq)]
pub(crate) struct GoogleBackend {
    api_key: String,
    endpoint: String,
}

impl GoogleBackend {
    pub(crate) fn new(api_key: String) -> Option<Self> {
        valid_google_key(&api_key).then(|| Self {
            api_key,
            endpoint: CLOUD_ENDPOINT.to_owned(),
        })
    }

    pub(crate) fn api_key(&self) -> &[u8] {
        self.api_key.as_bytes()
    }

    #[cfg(test)]
    fn with_endpoint(mut self, endpoint: String) -> Self {
        self.endpoint = endpoint;
        self
    }
}

impl TranslationBackend for GoogleBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, &'static str> {
        let mut body =
            serde_json::json!({"q": source, "target": language_code(target), "format": "text"});
        if let Some(language) = source_language {
            body["source"] = language_code(language).into();
        }

        let body = body.to_string();
        if body.len() > 100_000 {
            return Err("The source text is too long for Google Translate.");
        }

        let config = format!(
            "header = \"Content-Type: application/json\"\nheader = \"X-goog-api-key: {}\"\ndata-binary = {}\n",
            self.api_key,
            serde_json::Value::String(body)
        );
        let (body, status) = google_request(&self.endpoint, &config)?;
        let response: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let key_rejected = response["error"]["details"]
            .as_array()
            .is_some_and(|details| {
                details
                    .iter()
                    .any(|detail| detail["reason"] == "API_KEY_INVALID")
            });
        let rate_limited = matches!(
            response["error"]["message"].as_str(),
            Some("Daily Limit Exceeded" | "User Rate Limit Exceeded")
        );
        match &status {
            b"200" => response["data"]["translations"][0]["translatedText"]
                .as_str()
                .map(|text| Translation {
                    text: decode_entities(text),
                })
                .ok_or("Google returned an invalid translation response."),
            b"403" if rate_limited => Err("Google's translation quota or rate limit was reached."),
            b"400" if key_rejected => {
                Err("Google denied access. Check the API key and Cloud Translation setup.")
            }
            b"401" | b"403" => {
                Err("Google denied access. Check the API key and Cloud Translation setup.")
            }
            b"429" => Err("Google's translation quota or rate limit was reached."),
            b"413" => Err("The source text is too long for Google Translate."),
            _ => Err("Google Translate could not complete the request."),
        }
    }
}

pub(crate) struct FreeGoogleBackend {
    endpoint: String,
}

impl FreeGoogleBackend {
    pub(crate) fn new() -> Self {
        Self {
            endpoint: FREE_ENDPOINT.to_owned(),
        }
    }
}

impl TranslationBackend for FreeGoogleBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, &'static str> {
        let source_language = source_language.map_or("auto", language_code);
        let config = format!(
            "get\ndata-urlencode = \"client=gtx\"\ndata-urlencode = \"sl={source_language}\"\ndata-urlencode = \"tl={}\"\ndata-urlencode = \"dt=t\"\ndata-urlencode = {}\n",
            language_code(target),
            serde_json::Value::String(format!("q={source}")),
        );
        let (body, status) = google_request(&self.endpoint, &config)?;
        match &status {
            b"200" => {
                let response: serde_json::Value = serde_json::from_slice(&body)
                    .map_err(|_| "Google returned an invalid translation response.")?;
                let text: String = response[0]
                    .as_array()
                    .ok_or("Google returned an invalid translation response.")?
                    .iter()
                    .filter_map(|segment| segment[0].as_str())
                    .collect();
                if text.is_empty() {
                    return Err("Google returned an empty translation.");
                }
                Ok(Translation { text })
            }
            b"429" => Err("The free Google Translate rate limit was reached."),
            b"413" | b"414" => Err("The source text is too long for free Google Translate."),
            _ => Err("Free Google Translate could not complete the request."),
        }
    }
}

fn google_request(endpoint: &str, config: &str) -> Result<(Vec<u8>, [u8; 3]), &'static str> {
    // Send credentials and text through stdin so neither appears in process arguments.
    let mut curl = Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--max-time",
            "20",
            "--max-filesize",
            "1048576",
            "--write-out",
            "%{http_code}",
            "--config",
            "-",
        ])
        .arg(endpoint)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start curl. Check that it is installed.")?;
    let request = curl
        .stdin
        .take()
        .expect("curl stdin is piped")
        .write_all(config.as_bytes());
    let output = curl
        .wait_with_output()
        .map_err(|_| "Could not read the Google response.")?;
    if output.status.code() == Some(28) {
        return Err("The Google translation request timed out.");
    }
    if !output.status.success() || request.is_err() {
        return Err("Could not reach Google Translate.");
    }
    let mut body = output.stdout;
    let status_offset = body.len().saturating_sub(3);
    let status = body[status_offset..]
        .try_into()
        .map_err(|_| "Google returned an invalid response.")?;
    body.truncate(status_offset);
    Ok((body, status))
}

fn valid_google_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn language_code(language: Language) -> &'static str {
    match language {
        Language::English => "en",
        Language::Chinese => "zh-CN",
        Language::Japanese => "ja",
        Language::Korean => "ko",
        Language::French => "fr",
        Language::German => "de",
    }
}

fn decode_entities(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut pieces = text.split('&');
    decoded.push_str(pieces.next().unwrap_or_default());
    for piece in pieces {
        let entity = piece.split_once(';').and_then(|(name, rest)| {
            let character = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| {
                        name.strip_prefix('#')
                            .and_then(|number| number.parse().ok())
                    })
                    .and_then(char::from_u32),
            }?;
            Some((character, rest))
        });
        if let Some((character, rest)) = entity {
            decoded.push(character);
            decoded.push_str(rest);
        } else {
            decoded.push('&');
            decoded.push_str(piece);
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    fn google_fixture(
        expected_body: serde_json::Value,
        status: &'static str,
        body: &'static str,
    ) -> (GoogleBackend, thread::JoinHandle<()>) {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = format!(
            "http://{}/language/translate/v2",
            server.local_addr().unwrap()
        );
        let response = thread::spawn(move || {
            let (mut connection, _) = server.accept().unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&mut connection);
            let mut line = String::new();
            request.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), "POST /language/translate/v2 HTTP/1.1");
            let mut headers = String::new();
            loop {
                line.clear();
                request.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                headers.push_str(&line.to_ascii_lowercase());
            }
            assert!(
                headers
                    .lines()
                    .any(|line| line == "x-goog-api-key: fixture-key")
            );
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut request_body = vec![0; length];
            request.read_exact(&mut request_body).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&request_body).unwrap(),
                expected_body,
            );
            write!(
                connection,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });

        (
            GoogleBackend::new("fixture-key".into())
                .unwrap()
                .with_endpoint(endpoint),
            response,
        )
    }

    #[test]
    fn google_returns_translated_text_for_a_plain_text_request() {
        let (backend, response) = google_fixture(
            serde_json::json!({"q": "It's \"cold\".\n雪", "target": "fr", "format": "text"}),
            "200 OK",
            r#"{"data":{"translations":[{"translatedText":"Il fait froid &amp; il neige."}]}}"#,
        );
        let backend: &dyn TranslationBackend = &backend;
        let translated = backend
            .translate("It's \"cold\".\n雪", None, Language::French)
            .unwrap();
        response.join().unwrap();
        assert_eq!(translated.text, "Il fait froid & il neige.");
    }

    #[test]
    fn google_reports_a_quota_error_for_a_rate_limited_request() {
        let (backend, response) = google_fixture(
            serde_json::json!({"q": "bonjour", "source": "fr", "target": "en", "format": "text"}),
            "403 Forbidden",
            r#"{"error":{"code":403,"message":"User Rate Limit Exceeded"}}"#,
        );
        let result = backend.translate("bonjour", Some(Language::French), Language::English);
        response.join().unwrap();
        assert_eq!(
            result.err(),
            Some("Google's translation quota or rate limit was reached.")
        );
    }

    #[test]
    fn free_mode_sends_an_encoded_request_without_a_key_and_combines_segments() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = format!("http://{}/translate_a/single", server.local_addr().unwrap());
        let response = thread::spawn(move || {
            let (mut connection, _) = server.accept().unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&mut connection);
            let mut first_line = String::new();
            request.read_line(&mut first_line).unwrap();
            assert_eq!(
                first_line.to_ascii_lowercase().trim_end(),
                "get /translate_a/single?client=gtx&sl=auto&tl=zh-cn&dt=t&q=hello+%26+%e9%9b%aa%0aworld%3f http/1.1",
            );
            for header in request.lines() {
                let header = header.unwrap();
                if header.is_empty() {
                    break;
                }
                assert!(!header.to_ascii_lowercase().starts_with("x-goog-api-key:"));
            }
            let body = r#"[[["你好。","Hello & 雪"],["世界？","world?"]],null,"en"]"#;
            write!(
                connection,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });

        let translated =
            FreeGoogleBackend { endpoint }.translate("Hello & 雪\nworld?", None, Language::Chinese);
        response.join().unwrap();
        assert_eq!(translated.unwrap().text, "你好。世界？");
    }
}
