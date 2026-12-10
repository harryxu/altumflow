use super::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
    http::{self, RequestError},
};

pub(crate) const GOOGLE_PROVIDER: GoogleProvider = GoogleProvider;

pub(crate) struct GoogleProvider;

impl TranslationProvider for GoogleProvider {
    fn id(&self) -> ProviderId {
        ProviderId("google")
    }

    fn name(&self) -> &'static str {
        "Google Translate"
    }

    fn icon(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../../assets/providers/google.svg"))
    }

    fn default_enabled(&self) -> bool {
        true
    }
}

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
    ) -> Result<Translation, TranslationError> {
        let mut body =
            serde_json::json!({"q": source, "target": language_code(target), "format": "text"});
        if let Some(language) = source_language {
            body["source"] = language_code(language).into();
        }

        let body = body.to_string();
        if body.len() > 100_000 {
            return Err(TranslationError::Runtime(
                "The source text is too long for Google Translate.",
            ));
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
                .ok_or(TranslationError::Runtime(
                    "Google returned an invalid translation response.",
                )),
            b"403" if rate_limited => Err(TranslationError::Runtime(
                "Google's translation quota or rate limit was reached.",
            )),
            b"400" if key_rejected => Err(TranslationError::Configuration(
                "Google denied access. Check the API key and Cloud Translation setup.",
            )),
            b"401" | b"403" => Err(TranslationError::Configuration(
                "Google denied access. Check the API key and Cloud Translation setup.",
            )),
            b"429" => Err(TranslationError::Runtime(
                "Google's translation quota or rate limit was reached.",
            )),
            b"413" => Err(TranslationError::Runtime(
                "The source text is too long for Google Translate.",
            )),
            _ => Err(TranslationError::Runtime(
                "Google Translate could not complete the request.",
            )),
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
    ) -> Result<Translation, TranslationError> {
        let source_language = source_language.map_or("auto", language_code);
        let config = format!(
            "get\ndata-urlencode = \"client=gtx\"\ndata-urlencode = \"sl={source_language}\"\ndata-urlencode = \"tl={}\"\ndata-urlencode = \"dt=t\"\ndata-urlencode = {}\n",
            language_code(target),
            serde_json::Value::String(format!("q={source}")),
        );
        let (body, status) = google_request(&self.endpoint, &config)?;
        match &status {
            b"200" => {
                let response: serde_json::Value = serde_json::from_slice(&body).map_err(|_| {
                    TranslationError::Runtime("Google returned an invalid translation response.")
                })?;
                let text: String = response[0]
                    .as_array()
                    .ok_or(TranslationError::Runtime(
                        "Google returned an invalid translation response.",
                    ))?
                    .iter()
                    .filter_map(|segment| segment[0].as_str())
                    .collect();
                if text.is_empty() {
                    return Err(TranslationError::Runtime(
                        "Google returned an empty translation.",
                    ));
                }
                Ok(Translation { text })
            }
            b"429" => Err(TranslationError::Runtime(
                "The free Google Translate rate limit was reached.",
            )),
            b"413" | b"414" => Err(TranslationError::Runtime(
                "The source text is too long for free Google Translate.",
            )),
            _ => Err(TranslationError::Runtime(
                "Free Google Translate could not complete the request.",
            )),
        }
    }
}

fn google_request(endpoint: &str, config: &str) -> Result<(Vec<u8>, [u8; 3]), TranslationError> {
    http::request(endpoint, config)
        .map_err(|error| match error {
            RequestError::Start => "Could not start curl. Check that it is installed.",
            RequestError::Read => "Could not read the Google response.",
            RequestError::Timeout => "The Google translation request timed out.",
            RequestError::Connection => "Could not reach Google Translate.",
            RequestError::InvalidResponse => "Google returned an invalid response.",
        })
        .map_err(TranslationError::Runtime)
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
mod tests;
