use std::{
    io::Write,
    process::{Command, Stdio},
};

pub(super) enum RequestError {
    Start,
    Read,
    Timeout,
    Connection,
    InvalidResponse,
}

pub(super) fn request(endpoint: &str, config: &str) -> Result<(Vec<u8>, [u8; 3]), RequestError> {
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
        .map_err(|_| RequestError::Start)?;
    let request = curl
        .stdin
        .take()
        .expect("curl stdin is piped")
        .write_all(config.as_bytes());
    let output = curl.wait_with_output().map_err(|_| RequestError::Read)?;
    if output.status.code() == Some(28) {
        return Err(RequestError::Timeout);
    }
    if !output.status.success() || request.is_err() {
        return Err(RequestError::Connection);
    }
    let mut body = output.stdout;
    let status_offset = body.len().saturating_sub(3);
    let status = body[status_offset..]
        .try_into()
        .map_err(|_| RequestError::InvalidResponse)?;
    body.truncate(status_offset);
    Ok((body, status))
}
