use embedded_svc::{
    http::{client::Client as HttpClient, Method as HttpMethod},
    io::Write,
};
use esp_idf_svc::http::client::{Configuration, EspHttpConnection};

use crate::{
    config::DeviceConfig,
    device_api::{
        ApiResponse, Method, ACCEPT_HEADER, BACKEND_BASE_URL, CONTENT_TYPE_HEADER,
        DEVICE_ID_HEADER, DEVICE_KEY_HEADER, FIRMWARE_VERSION_HEADER, JSON_MEDIA_TYPE,
        SCREEN_HEADER,
    },
    display::SELECTED_CONTROLLER,
    FIRMWARE_VERSION,
};

/// Responses larger than this are truncated; device endpoints return small JSON.
const RESPONSE_LIMIT: usize = 4 * 1024;
/// Device endpoints answer quickly; give up on one that doesn't.
const REQUEST_TIMEOUT_SECS: u64 = 15;

pub fn http_client(timeout_secs: u64) -> anyhow::Result<HttpClient<EspHttpConnection>> {
    let http_config = Configuration {
        crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
        timeout: Some(std::time::Duration::from_secs(timeout_secs)),
        // Redirect `Location` headers (e.g. GitHub release assets) exceed the 512 B default.
        buffer_size: Some(4096),
        buffer_size_tx: Some(2048),
        ..Default::default()
    };
    Ok(HttpClient::wrap(EspHttpConnection::new(&http_config)?))
}

/// Sends one device-authenticated request to `BACKEND_BASE_URL + path`.
pub fn request(
    config: &DeviceConfig,
    method: Method,
    path: &str,
    body: Option<&str>,
) -> anyhow::Result<ApiResponse> {
    if !config.has_device_credentials() {
        anyhow::bail!("device credentials are not provisioned");
    }
    let mut client = http_client(REQUEST_TIMEOUT_SECS)?;
    let content_length = body.map(|value| value.len().to_string());
    let mut headers = vec![
        (ACCEPT_HEADER, JSON_MEDIA_TYPE),
        (DEVICE_ID_HEADER, config.device_id.as_str()),
        (DEVICE_KEY_HEADER, config.device_key.as_str()),
        (FIRMWARE_VERSION_HEADER, FIRMWARE_VERSION),
        (SCREEN_HEADER, SELECTED_CONTROLLER.name()),
    ];
    if let Some(length) = content_length.as_deref() {
        headers.push((CONTENT_TYPE_HEADER, JSON_MEDIA_TYPE));
        headers.push(("content-length", length));
    }
    let url = format!("{BACKEND_BASE_URL}{path}");
    let method = match method {
        Method::Get => HttpMethod::Get,
        Method::Post => HttpMethod::Post,
    };
    let mut request = client.request(method, &url, &headers)?;
    if let Some(body) = body {
        request.write_all(body.as_bytes())?;
        request.flush()?;
    }
    let mut response = request.submit()?;
    let status = response.status();
    let mut body = Vec::new();
    // On the heap, to spare the main task's stack.
    let mut buffer = vec![0u8; 512];
    loop {
        let read = response.read(&mut buffer)?;
        if read == 0 || body.len() >= RESPONSE_LIMIT {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(RESPONSE_LIMIT);
    Ok(ApiResponse { status, body })
}
