use super::Slice;
use crate::playback::{
    Media, Playback,
    buffer::{Cache, Lease, Origin},
    traffic::Delivery,
};
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use http_range_header::{EndPosition, ParsedRanges, StartPosition, parse_range_header};
use std::ops::Range;
use uuid::Uuid;

pub(super) async fn prefix(
    playback: &Playback,
    media: Media<'_>,
    header: Option<&HeaderValue>,
    slice: Slice,
    mut delivery: Delivery,
) -> Response {
    let (Some(session), Some(queue), Some(index)) = (slice.session, slice.queue, slice.index)
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let range = header
        .and_then(|value| value.to_str().ok())
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.split_once('-'))
        .and_then(|(start, end)| {
            Some(start.parse::<usize>().ok()?..end.parse::<usize>().ok()?.checked_add(1)?)
        });
    let Some(range) = range.filter(|range| !range.is_empty()) else {
        return unsatisfiable(None);
    };
    let Ok(fetch) = playback.prefix(session, queue, index, media, range.end) else {
        return StatusCode::CONFLICT.into_response();
    };
    delivery.prefetch_id = Some(fetch.id);
    let Ok(lease) = fetch.ready().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    delivery.attach(&lease);
    let data = lease.prefix(range.clone());
    if data.is_empty() {
        return unsatisfiable(lease.length());
    }
    let size = media.direct_size().or_else(|| lease.length());
    let total = size.map_or("*".into(), |size| size.to_string());
    let len = data.len();
    let range = format!("bytes {}-{}/{total}", range.start, range.start + len - 1);
    let body = futures_util::stream::once(async move {
        delivery.sent(data.len());
        Ok::<_, std::io::Error>(data)
    });
    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, media.mime())
        .header(header::CONTENT_RANGE, range)
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .body(axum::body::Body::from_stream(body))
        .unwrap()
}

pub(super) struct Transfer {
    pub bytes: Range<usize>,
    pub size: Option<usize>,
    pub partial: bool,
    pub lease: Option<Lease>,
}

impl Transfer {
    fn stream(bytes: Range<usize>, size: Option<usize>) -> Self {
        Self {
            bytes,
            size,
            partial: false,
            lease: None,
        }
    }

    fn partial(bytes: Range<usize>, size: Option<usize>, lease: Option<Lease>) -> Self {
        Self {
            bytes,
            size,
            partial: true,
            lease,
        }
    }
}

pub(super) fn unsatisfiable(size: Option<usize>) -> Response {
    let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    if let Some(size) = size {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes */{size}").parse().unwrap(),
        );
    }
    response
}

fn resolve(request: &ParsedRanges, size: usize) -> Option<Range<usize>> {
    if size == 0 {
        return None;
    }
    if let StartPosition::FromLast(count) = request.ranges[0].start {
        return Some(size.saturating_sub(usize::try_from(count).unwrap_or(usize::MAX))..size);
    }
    let ranges = request.validate(size as u64).ok()?;
    let range = &ranges[0];
    (!range.is_empty()).then(|| *range.start() as usize..*range.end() as usize + 1)
}

pub(super) async fn prepare(
    cache: &Cache,
    media: Media<'_>,
    header: Option<&HeaderValue>,
    slice: &Slice,
    capacity: usize,
    request_id: Uuid,
) -> Result<Transfer, Response> {
    let size = cache.length(media);
    let Some(header) = header else {
        let limit = slice
            .length
            .map_or(usize::MAX, |n| slice.start.saturating_add(n));
        let end = limit.min(size.unwrap_or(usize::MAX));
        if slice.start >= end {
            return Err(unsatisfiable(size));
        }
        return Ok(Transfer::stream(slice.start..end, size));
    };
    let parsed = header
        .to_str()
        .ok()
        .and_then(|s| parse_range_header(s).ok())
        .ok_or_else(|| unsatisfiable(size))?;
    let [range] = parsed.ranges.as_slice() else {
        return Err(unsatisfiable(size));
    };
    if let Some(size) = size {
        let bytes = resolve(&parsed, size).ok_or_else(|| unsatisfiable(Some(size)))?;
        return Ok(Transfer::partial(bytes, Some(size), None));
    }
    match (range.start, range.end) {
        (StartPosition::Index(0), EndPosition::LastByte) if !slice.seekable => {
            return Ok(Transfer::stream(0..usize::MAX, None));
        }
        (StartPosition::Index(start), EndPosition::Index(end)) => {
            let start = usize::try_from(start).map_err(|_| unsatisfiable(None))?;
            let end = usize::try_from(end.saturating_add(1)).unwrap_or(usize::MAX);
            if start >= end {
                return Err(unsatisfiable(None));
            }
            if end - start <= capacity {
                let lease = cache.reserve(media, start..end, Origin::Request(request_id, "range"));
                lease
                    .prepare()
                    .await
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
                let size = lease.length();
                let end = end.min(size.unwrap_or(end));
                if start >= end {
                    return Err(unsatisfiable(size));
                }
                return Ok(Transfer::partial(start..end, size, Some(lease)));
            }
        }
        _ => {}
    }
    // A seekable response needs the exact length even when the client starts at zero.
    let (size, lease) = Lease::measure(cache, media, request_id)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let bytes = resolve(&parsed, size).ok_or_else(|| unsatisfiable(Some(size)))?;
    let retained = lease.contains(bytes.start).then_some(lease);
    Ok(Transfer::partial(bytes, Some(size), retained))
}
