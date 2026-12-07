use super::{Language, Translation, TranslationBackend, google_request, language_code};

const ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

pub(crate) struct FreeGoogleBackend {
    endpoint: String,
}

impl FreeGoogleBackend {
    pub(crate) fn new() -> Self {
        Self {
            endpoint: ENDPOINT.to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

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
