use std::{
    io::Write,
    process::{Command, Stdio},
};

const GOOGLE_ENDPOINT: &str = "https://translation.googleapis.com/language/translate/v2";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Chinese,
    Japanese,
    Korean,
    French,
    German,
}

impl Language {
    pub const ALL: [Self; 6] = [
        Self::English,
        Self::Chinese,
        Self::Japanese,
        Self::Korean,
        Self::French,
        Self::German,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Chinese => "Chinese",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
            Self::French => "French",
            Self::German => "German",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
            Self::Japanese => "ja",
            Self::Korean => "ko",
            Self::French => "fr",
            Self::German => "de",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
}

impl Provider {
    pub const ALL: [Self; 1] = [Self::Google];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Translate",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Google => 0,
        }
    }
}

pub struct Translation {
    pub text: String,
}

pub trait TranslationBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, &'static str>;
}

pub struct GoogleBackend {
    api_key: String,
    endpoint: String,
}

impl GoogleBackend {
    pub fn new(api_key: String) -> Self {
        Self {
            api_key,
            endpoint: GOOGLE_ENDPOINT.to_owned(),
        }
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
        if !valid_google_key(&self.api_key) {
            return Err("Enter a valid Google Cloud API key in Settings.");
        }
        let mut body = serde_json::json!({"q": source, "target": target.code(), "format": "text"});
        if let Some(language) = source_language {
            body["source"] = language.code().into();
        }

        let body = body.to_string();
        if body.len() > 100_000 {
            return Err("The source text is too long for Google Translate.");
        }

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
            .arg(&self.endpoint)
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "Could not start curl. Check that it is installed.")?;
        let request = writeln!(
            curl.stdin.take().expect("curl stdin is piped"),
            "header = \"Content-Type: application/json\"\nheader = \"X-goog-api-key: {}\"\ndata-binary = {}",
            self.api_key,
            serde_json::Value::String(body)
        );
        let output = curl
            .wait_with_output()
            .map_err(|_| "Could not read the Google response.")?;
        if output.status.code() == Some(28) {
            return Err("The Google translation request timed out.");
        }
        if !output.status.success() || request.is_err() {
            return Err("Could not reach Google Translate.");
        }
        let (body, status) = output
            .stdout
            .split_at(output.stdout.len().saturating_sub(3));
        let response: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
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
        match status {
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

pub fn valid_google_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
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
            GoogleBackend::new("fixture-key".into()).with_endpoint(endpoint),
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
}
