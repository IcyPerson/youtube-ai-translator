use reqwest::blocking::Client;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::time::Duration;

const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_FRAME_BYTES: usize = 900 * 1024;
const CHUNK_CHARS: usize = 60 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchRequest {
    #[serde(rename = "type")]
    message_type: String,
    id: Option<String>,
    url: Option<String>,
    method: Option<String>,
    headers: Option<std::collections::HashMap<String, String>>,
    body: Option<String>,
    timeout_ms: Option<u64>,
}

fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut size = [0_u8; 4];
    match reader.read_exact(&mut size) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }

    let length = u32::from_ne_bytes(size) as usize;
    if length == 0 || length > MAX_INPUT_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid native message size"));
    }

    let mut payload = vec![0_u8; length];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

fn write_frame<W: Write>(writer: &mut W, value: &Value) -> io::Result<()> {
    let payload = serde_json::to_vec(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "native response frame too large"));
    }

    let length = u32::try_from(payload.len())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(&length.to_ne_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()
}

fn send_error<W: Write>(writer: &mut W, id: Option<&str>, message: &str) -> io::Result<()> {
    write_frame(
        writer,
        &json!({
            "type": "error",
            "id": id.unwrap_or(""),
            "message": message
        }),
    )
}

fn validate_url(raw: &str) -> Result<reqwest::Url, String> {
    if raw.len() > 16_384 {
        return Err("URL_TOO_LONG".to_string());
    }
    let parsed = reqwest::Url::parse(raw).map_err(|_| "INVALID_URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("UNSUPPORTED_URL_SCHEME".to_string());
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("INVALID_URL_AUTHORITY".to_string());
    }
    Ok(parsed)
}

fn perform_request(request: &FetchRequest) -> Result<(u16, bool, String), String> {
    let raw_url = request.url.as_deref().ok_or_else(|| "MISSING_URL".to_string())?;
    let url = validate_url(raw_url)?;
    let method_text = request.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let method = match method_text.as_str() {
        "GET" => Method::GET,
        "HEAD" => Method::HEAD,
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "PATCH" => Method::PATCH,
        "DELETE" => Method::DELETE,
        "OPTIONS" => Method::OPTIONS,
        _ => return Err("UNSUPPORTED_HTTP_METHOD".to_string()),
    };

    let timeout = Duration::from_millis(request.timeout_ms.unwrap_or(15_000).clamp(1_000, 120_000));
    // no_proxy() disables reqwest's automatic environment/system proxy discovery.
    // The process still follows the operating system's routing table and VPN/TUN.
    let client = Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .build()
        .map_err(|error| format!("HTTP_CLIENT_INIT: {error}"))?;

    let mut builder = client.request(method, url);
    if let Some(headers) = &request.headers {
        for (raw_name, raw_value) in headers {
            let name = HeaderName::from_bytes(raw_name.as_bytes())
                .map_err(|_| format!("INVALID_HEADER_NAME: {raw_name}"))?;
            let lower = name.as_str();
            if matches!(
                lower,
                "host" | "content-length" | "connection" | "transfer-encoding" |
                "proxy-authorization" | "proxy-connection"
            ) {
                continue;
            }
            let value = HeaderValue::from_str(raw_value)
                .map_err(|_| format!("INVALID_HEADER_VALUE: {raw_name}"))?;
            builder = builder.header(name, value);
        }
    }

    if let Some(body) = &request.body {
        builder = builder.body(body.clone());
    }

    let response = builder.send().map_err(|error| {
        if error.is_timeout() {
            "ERR_TIMEOUT".to_string()
        } else {
            format!("HTTP_REQUEST_FAILED: {error}")
        }
    })?;
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| format!("HTTP_RESPONSE_READ_FAILED: {error}"))?;
    Ok((status.as_u16(), status.is_success(), body))
}

fn send_body_chunks<W: Write>(
    writer: &mut W,
    id: &str,
    status: u16,
    ok: bool,
    body: &str,
) -> io::Result<()> {
    write_frame(
        writer,
        &json!({ "type": "start", "id": id, "status": status, "ok": ok }),
    )?;

    let mut chunk = String::new();
    let mut count = 0_usize;
    for character in body.chars() {
        chunk.push(character);
        count += 1;
        if count >= CHUNK_CHARS {
            write_frame(writer, &json!({ "type": "chunk", "id": id, "data": chunk }))?;
            chunk = String::new();
            count = 0;
        }
    }
    if !chunk.is_empty() {
        write_frame(writer, &json!({ "type": "chunk", "id": id, "data": chunk }))?;
    }

    write_frame(writer, &json!({ "type": "done", "id": id }))
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();

    let Some(payload) = read_frame(&mut input)? else {
        return Ok(());
    };
    let value: Value = serde_json::from_slice(&payload)?;
    let request: FetchRequest = serde_json::from_value(value)?;

    if request.message_type == "ping" {
        write_frame(&mut output, &json!({ "type": "pong" }))?;
        return Ok(());
    }

    if request.message_type != "fetch" {
        send_error(&mut output, request.id.as_deref(), "UNSUPPORTED_MESSAGE_TYPE")?;
        return Ok(());
    }

    let id = request.id.as_deref().unwrap_or("");
    if id.is_empty() {
        send_error(&mut output, None, "MISSING_REQUEST_ID")?;
        return Ok(());
    }

    match perform_request(&request) {
        Ok((status, ok, body)) => send_body_chunks(&mut output, id, status, ok, &body)?,
        Err(message) => send_error(&mut output, Some(id), &message)?,
    }

    Ok(())
}

fn main() {
    if let Err(error) = run() {
        // Native messaging stdout is reserved for framed JSON messages.
        eprintln!("ytfa-direct-host: {error}");
        std::process::exit(1);
    }
}
