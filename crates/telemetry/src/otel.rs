use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

struct Exporter {
    endpoint: String,
    service_name: String,
    client: reqwest::Client,
}

static EXPORTER: OnceLock<Option<Exporter>> = OnceLock::new();
static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Initialises the optional OTLP/HTTP JSON trace exporter.
/// Enable by setting OTEL_EXPORTER_OTLP_TRACES_ENDPOINT or OTEL_EXPORTER_OTLP_ENDPOINT.
pub fn init(service_name: &str) {
    let _ = EXPORTER.get_or_init(|| {
        let raw = std::env::var("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT")
            .ok()
            .or_else(|| std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT").ok())?;
        let raw = raw.trim().trim_end_matches('/');
        if raw.is_empty() {
            return None;
        }
        let endpoint = if raw.ends_with("/v1/traces") {
            raw.to_owned()
        } else {
            format!("{raw}/v1/traces")
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .no_proxy()
            .build()
            .ok()?;
        Some(Exporter {
            endpoint,
            service_name: service_name.to_owned(),
            client,
        })
    });
}

pub fn enabled() -> bool {
    EXPORTER.get().is_some_and(Option::is_some)
}

pub fn new_trace_id() -> String {
    let now = now_unix_nanos() as u64;
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{now:016x}{counter:016x}")
}

pub fn new_span_id() -> String {
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let time = now_unix_nanos() & 0xffff_ffff;
    format!("{time:08x}{counter:08x}")
}

pub fn now_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

pub fn parse_traceparent(header: &str) -> Option<(String, Option<String>)> {
    let mut parts = header.trim().split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let _flags = parts.next()?;
    if parts.next().is_some() || version != "00" {
        return None;
    }
    if trace_id.len() != 32 || !trace_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    if parent_id.len() != 16 || !parent_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some((
        trace_id.to_ascii_lowercase(),
        Some(parent_id.to_ascii_lowercase()),
    ))
}

pub fn traceparent(trace_id: &str, span_id: &str) -> String {
    format!("00-{trace_id}-{span_id}-01")
}

pub fn record_http_span(
    trace_id: &str,
    span_id: &str,
    parent_span_id: Option<&str>,
    method: &str,
    route: &str,
    status: &str,
    start_unix_nanos: u128,
    duration_seconds: f64,
) {
    let end_unix_nanos = start_unix_nanos + (duration_seconds * 1_000_000_000.0) as u128;
    export_span(
        trace_id,
        span_id,
        parent_span_id,
        &format!("{method} {route}"),
        2,
        start_unix_nanos,
        end_unix_nanos,
        vec![
            ("http.method", method.to_owned()),
            ("http.route", route.to_owned()),
            ("http.status_code", status.to_owned()),
        ],
    );
}

#[allow(clippy::too_many_arguments)]
pub fn record_job_span(
    trace_id: &str,
    span_id: &str,
    kind: &str,
    logical_id: &str,
    outcome: &str,
    duration_seconds: f64,
) {
    let end = now_unix_nanos();
    let start = end.saturating_sub((duration_seconds * 1_000_000_000.0) as u128);
    export_span(
        trace_id,
        span_id,
        None,
        &format!("durable {kind}"),
        1,
        start,
        end,
        vec![
            ("job.kind", kind.to_owned()),
            ("job.logical_id", logical_id.to_owned()),
            ("job.outcome", outcome.to_owned()),
        ],
    );
}

#[allow(clippy::too_many_arguments)]
fn export_span(
    trace_id: &str,
    span_id: &str,
    parent_span_id: Option<&str>,
    name: &str,
    kind: u8,
    start_unix_nanos: u128,
    end_unix_nanos: u128,
    attributes: Vec<(&str, String)>,
) {
    let Some(exporter) = EXPORTER.get().and_then(Option::as_ref) else {
        return;
    };
    let payload = otlp_payload(
        &exporter.service_name,
        trace_id,
        span_id,
        parent_span_id,
        name,
        kind,
        start_unix_nanos,
        end_unix_nanos,
        attributes,
    );
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let endpoint = exporter.endpoint.clone();
    let client = exporter.client.clone();
    runtime.spawn(async move {
        let _ = client.post(endpoint).json(&payload).send().await;
    });
}

#[allow(clippy::too_many_arguments)]
fn otlp_payload(
    service_name: &str,
    trace_id: &str,
    span_id: &str,
    parent_span_id: Option<&str>,
    name: &str,
    kind: u8,
    start_unix_nanos: u128,
    end_unix_nanos: u128,
    attributes: Vec<(&str, String)>,
) -> Value {
    let mut span = json!({
        "traceId": trace_id,
        "spanId": span_id,
        "name": name,
        "kind": kind,
        "startTimeUnixNano": start_unix_nanos.to_string(),
        "endTimeUnixNano": end_unix_nanos.to_string(),
        "attributes": attributes
            .into_iter()
            .map(|(key, value)| json!({"key": key, "value": {"stringValue": value}}))
            .collect::<Vec<_>>(),
    });
    if let Some(parent) = parent_span_id {
        span["parentSpanId"] = json!(parent);
    }
    json!({
        "resourceSpans": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": service_name}}
                ]
            },
            "scopeSpans": [{
                "scope": {"name": "fluxpay"},
                "spans": [span]
            }]
        }]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_traceparent_and_rejects_invalid() {
        let trace = "0123456789abcdef0123456789abcdef";
        let span = "0123456789abcdef";
        assert_eq!(
            parse_traceparent(&format!("00-{trace}-{span}-01")),
            Some((trace.to_owned(), Some(span.to_owned())))
        );
        assert!(parse_traceparent("00-short-0123456789abcdef-01").is_none());
        assert!(
            parse_traceparent("01-0123456789abcdef0123456789abcdef-0123456789abcdef-01").is_none()
        );
        assert!(parse_traceparent("garbage").is_none());
    }

    #[test]
    fn builds_otlp_json_shape() {
        let payload = otlp_payload(
            "fluxpay-api",
            "0123456789abcdef0123456789abcdef",
            "0123456789abcdef",
            Some("fedcba9876543210"),
            "GET /health",
            2,
            100,
            250,
            vec![("http.status_code", "200".into())],
        );
        assert_eq!(
            payload["resourceSpans"][0]["resource"]["attributes"][0]["value"]["stringValue"],
            "fluxpay-api"
        );
        let span = &payload["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(span["parentSpanId"], "fedcba9876543210");
        assert_eq!(span["startTimeUnixNano"], "100");
        assert_eq!(span["attributes"][0]["key"], "http.status_code");
    }
}
