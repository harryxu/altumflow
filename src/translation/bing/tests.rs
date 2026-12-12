use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

fn request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let request = line.trim_end().to_owned();
    let mut length = 0;
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (request, body)
}

fn reply(stream: &mut TcpStream, body: &str) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn bing_fixture(
    from: &'static str,
    to: &'static str,
    response: &'static str,
) -> (BingBackend, thread::JoinHandle<()>) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let endpoint = format!("http://{}/translator", server.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let mut stream = http::accept_with_timeout(&server, Duration::from_secs(5));
        assert_eq!(request(&mut stream).0, "GET /translator HTTP/1.1");
        reply(
            &mut stream,
            r#"<div data-iid="translator.1"></div><script>var config = {IG:"fixture-ig"}; var params_AbusePreventionHelper = [12345,"fixture-token",3600000];</script>"#,
        );
        drop(stream);

        let mut stream = http::accept_with_timeout(&server, Duration::from_secs(5));
        let (line, body) = request(&mut stream);
        let query = line
            .strip_prefix("POST /ttranslatev3?")
            .unwrap()
            .strip_suffix(" HTTP/1.1")
            .unwrap();
        let query: std::collections::BTreeMap<_, _> =
            url::form_urlencoded::parse(query.as_bytes()).collect();
        assert_eq!(query["IG"], "fixture-ig");
        assert_eq!(query["IID"], "translator.1");
        let form: std::collections::BTreeMap<_, _> = url::form_urlencoded::parse(&body).collect();
        assert_eq!(form["fromLang"], from);
        assert_eq!(form["to"], to);
        assert_eq!(form["text"], "Hello & 雪\nworld?");
        assert_eq!(form["key"], "12345");
        assert_eq!(form["token"], "fixture-token");
        reply(&mut stream, response);
    });
    (BingBackend { endpoint }, worker)
}

#[test]
fn bing_translates_into_simplified_chinese_without_user_credentials() {
    let (backend, worker) = bing_fixture(
        "auto-detect",
        "zh-Hans",
        r#"[{"translations":[{"text":"你好，世界！","to":"zh-Hans"}]}]"#,
    );
    let result = backend
        .translate("Hello & 雪\nworld?", None, Language::Chinese)
        .unwrap();
    assert_eq!(result.text, "你好，世界！");
    worker.join().unwrap();
}

#[test]
fn bing_reports_a_rate_limit_from_a_successful_http_response() {
    let (backend, worker) = bing_fixture("en", "fr", r#"{"StatusCode":401}"#);
    let result = backend.translate(
        "Hello & 雪\nworld?",
        Some(Language::English),
        Language::French,
    );
    assert_eq!(
        result.err(),
        Some(crate::translation::TranslationError::Runtime(
            "The Bing Translator rate limit was reached."
        ))
    );
    worker.join().unwrap();
}

#[test]
fn bing_provider_exposes_svg_icon() {
    let icon = BING_PROVIDER.icon().expect("Bing has an icon");
    assert!(std::str::from_utf8(icon).unwrap().starts_with("<svg"));
    assert_eq!(BING_PROVIDER.id(), ProviderId("bing"));
    assert!(!BING_PROVIDER.default_enabled());
}
