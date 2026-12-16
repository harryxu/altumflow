mod settings;

pub(super) use settings::provider_settings;

use serde_json::Value;
use url::Url;

use crate::translation::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
    http::{self, RequestError},
};

const BING_PROVIDER: BingProvider = BingProvider;

struct BingProvider;

impl TranslationProvider for BingProvider {
    fn id(&self) -> ProviderId {
        ProviderId("bing")
    }

    fn name(&self) -> &'static str {
        "Bing Translator"
    }

    fn icon(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("icon.svg"))
    }
}

const WEBSITE: &str = "https://www.bing.com/translator";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0.0.0 Safari/537.36 Edg/153.0.0.0";
const SETUP_FAILED: &str = "Bing returned an invalid translator page.";
const REQUEST_FAILED: &str = "Bing Translator could not complete the request.";
const RATE_LIMIT: &str = "The Bing Translator rate limit was reached.";
const TOO_LONG: &str = "The source text is too long for Bing Translator.";

struct BingBackend {
    endpoint: String,
}

impl BingBackend {
    fn new() -> Self {
        Self {
            endpoint: WEBSITE.to_owned(),
        }
    }
}

impl TranslationBackend for BingBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        // Match Bing's EPT request limit in UTF-16 code units.
        if source.encode_utf16().count() > 3000 {
            return Err(TranslationError::Runtime(TOO_LONG));
        }

        // Use the webpage's session parameters for the translation endpoint on the same host.
        // Protocol reference: https://github.com/plainheart/bing-translate-api/blob/master/src/index.js
        let config = format!(
            "location\nmax-redirs = 3\nproto-redir = \"=https\"\nuser-agent = \"{USER_AGENT}\"\nwrite-out = \"\\n%{{url_effective}}%{{http_code}}\"\n"
        );
        let (page, status) = request(&self.endpoint, &config)?;
        check_status(status)?;
        let page = String::from_utf8_lossy(&page);
        let (html, effective_url) = page
            .rsplit_once('\n')
            .ok_or(TranslationError::Runtime(SETUP_FAILED))?;
        let website =
            Url::parse(effective_url).map_err(|_| TranslationError::Runtime(SETUP_FAILED))?;
        if self.endpoint == WEBSITE
            && (website.scheme() != "https"
                || !website
                    .host_str()
                    .is_some_and(|host| host == "bing.com" || host.ends_with(".bing.com")))
        {
            return Err(TranslationError::Runtime(SETUP_FAILED));
        }

        let ig = field(html, "IG:\"").ok_or(TranslationError::Runtime(SETUP_FAILED))?;
        let iid = field(html, "data-iid=\"").ok_or(TranslationError::Runtime(SETUP_FAILED))?;
        let (_, helper) = html
            .split_once("params_AbusePreventionHelper")
            .ok_or(TranslationError::Runtime(SETUP_FAILED))?;
        let helper = helper
            .trim_start()
            .strip_prefix('=')
            .ok_or(TranslationError::Runtime(SETUP_FAILED))?;
        let (key, token, _) = serde_json::Deserializer::from_str(helper)
            .into_iter::<(u64, String, u64)>()
            .next()
            .and_then(Result::ok)
            .filter(|(key, token, _)| *key != 0 && !token.is_empty())
            .ok_or(TranslationError::Runtime(SETUP_FAILED))?;

        let mut endpoint = website
            .join("/ttranslatev3")
            .map_err(|_| TranslationError::Runtime(SETUP_FAILED))?;
        // All languages exposed by Altumflow are supported by Bing's EPT endpoint.
        endpoint.query_pairs_mut().extend_pairs([
            ("isVertical", "1"),
            ("IG", ig),
            ("IID", iid),
            ("SFX", "1"),
            ("ref", "TThis"),
            ("edgepdftranslator", "1"),
        ]);
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                (
                    "fromLang",
                    source_language.map_or("auto-detect", language_code),
                ),
                ("to", language_code(target)),
                ("text", source),
                ("key", &key.to_string()),
                ("token", &token),
            ])
            .finish();
        let config = format!(
            "user-agent = \"{USER_AGENT}\"\nreferer = {}\nheader = \"Content-Type: application/x-www-form-urlencoded\"\ndata-binary = \"{form}\"\n",
            Value::String(website.into()),
        );

        let (response, status) = request(endpoint.as_str(), &config)?;
        check_status(status)?;
        let response: Value = serde_json::from_slice(&response).map_err(|_| {
            TranslationError::Runtime("Bing returned an invalid translation response.")
        })?;
        if response["ShowCaptcha"] == true {
            return Err(TranslationError::Runtime(
                "Bing Translator requires verification. Try again later.",
            ));
        }
        let reported_status = response["StatusCode"]
            .as_u64()
            .or_else(|| response["statusCode"].as_u64());
        match reported_status {
            Some(401 | 429) => return Err(TranslationError::Runtime(RATE_LIMIT)),
            Some(413) => return Err(TranslationError::Runtime(TOO_LONG)),
            Some(200) | None => {}
            _ => return Err(TranslationError::Runtime(REQUEST_FAILED)),
        }
        response[0]["translations"][0]["text"]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(|text| Translation {
                text: text.to_owned(),
            })
            .ok_or(TranslationError::Runtime(
                "Bing returned an invalid translation response.",
            ))
    }
}

fn field<'a>(html: &'a str, prefix: &str) -> Option<&'a str> {
    let (_, tail) = html.split_once(prefix)?;
    let (value, _) = tail.split_once('"')?;
    (!value.is_empty()).then_some(value)
}

fn request(endpoint: &str, config: &str) -> Result<(Vec<u8>, [u8; 3]), TranslationError> {
    http::request(endpoint, config)
        .map_err(|error| match error {
            RequestError::Start => "Could not start curl. Check that it is installed.",
            RequestError::Timeout => "The Bing translation request timed out.",
            RequestError::Connection => "Could not reach Bing Translator.",
            RequestError::Read | RequestError::InvalidResponse => REQUEST_FAILED,
        })
        .map_err(TranslationError::Runtime)
}

fn check_status(status: [u8; 3]) -> Result<(), TranslationError> {
    match &status {
        b"200" => Ok(()),
        b"401" | b"429" => Err(TranslationError::Runtime(RATE_LIMIT)),
        b"413" => Err(TranslationError::Runtime(TOO_LONG)),
        _ => Err(TranslationError::Runtime(REQUEST_FAILED)),
    }
}

fn language_code(language: Language) -> &'static str {
    match language {
        Language::Chinese => "zh-Hans",
        Language::English => "en",
        Language::Japanese => "ja",
        Language::Korean => "ko",
        Language::French => "fr",
        Language::German => "de",
    }
}

#[cfg(test)]
mod tests;
