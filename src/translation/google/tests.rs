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
        Some(crate::translation::TranslationError::Runtime(
            "Google's translation quota or rate limit was reached."
        ))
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

#[test]
fn google_provider_exposes_svg_icon() {
    let icon = GOOGLE_PROVIDER.icon().expect("Google has an icon");
    assert!(std::str::from_utf8(icon).unwrap().starts_with("<svg"));
    assert_eq!(GOOGLE_PROVIDER.id(), ProviderId("google"));
    assert!(GOOGLE_PROVIDER.default_enabled());
}
