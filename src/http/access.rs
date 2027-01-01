use axum::{
    body::Body,
    extract::{ConnectInfo, Request},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::Response,
};
use chrono::Local;
use http_body::{Body as _, Frame, SizeHint};
use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};
use uuid::Uuid;

pub const REQUEST_ID: &str = "x-hibari-request-id";

#[derive(Clone, Copy)]
pub struct RequestId(pub Uuid);

pub async fn internal(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .unwrap_or_else(Uuid::new_v4);
    request.extensions_mut().insert(RequestId(id));
    next.run(request).await
}

pub async fn external(mut request: Request, next: Next) -> Response {
    let id = Uuid::new_v4();
    request.headers_mut().remove(REQUEST_ID);
    request.extensions_mut().insert(RequestId(id));
    let head = request.method() == Method::HEAD;
    let mut access = Access::new(&request, id);
    let (parts, body) = next.run(request).await.into_parts();
    access.status = parts.status.as_u16();
    if head || parts.status == StatusCode::SWITCHING_PROTOCOLS || body.is_end_stream() {
        access.outcome = "completed";
        return Response::from_parts(parts, body);
    }
    let expected = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .or_else(|| body.size_hint().exact());
    Response::from_parts(
        parts,
        Body::new(Counted {
            body,
            access,
            expected,
        }),
    )
}

struct Access {
    start: Instant,
    id: Uuid,
    address: String,
    request: String,
    referer: String,
    agent: String,
    range: String,
    status: u16,
    bytes: u64,
    outcome: &'static str,
}

fn header_value(headers: &HeaderMap, name: header::HeaderName) -> String {
    headers.get(name).map_or_else(
        || "-".into(),
        |value| String::from_utf8_lossy(value.as_bytes()).into_owned(),
    )
}

impl Access {
    fn new(request: &Request, id: Uuid) -> Self {
        let headers = request.headers();
        let uri = request
            .uri()
            .path_and_query()
            .map_or("/", |uri| uri.as_str());
        Self {
            start: Instant::now(),
            id,
            address: request
                .extensions()
                .get::<ConnectInfo<crate::net::TcpConnection>>()
                .map_or_else(|| "-".into(), |peer| crate::net::peer_address(peer.0.peer)),
            request: format!("{} {uri} {:?}", request.method(), request.version()),
            referer: header_value(headers, header::REFERER),
            agent: header_value(headers, header::USER_AGENT),
            range: header_value(headers, header::RANGE),
            status: 499,
            bytes: 0,
            outcome: "disconnected",
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        crate::logging::record!(INFO, Access, "finished",
            request_id = %self.id,
            remote_addr = self.address,
            remote_user = "-",
            time_local = %Local::now().format("%d/%b/%Y:%H:%M:%S %z"),
            request = self.request,
            status = self.status,
            body_bytes_sent = self.bytes,
            http_referer = self.referer,
            http_user_agent = self.agent,
            duration_ms = self.start.elapsed().as_millis() as u64,
            range = self.range,
            outcome = self.outcome,
            "HTTP request"
        );
    }
}

struct Counted {
    body: Body,
    access: Access,
    expected: Option<u64>,
}

impl http_body::Body for Counted {
    type Data = bytes::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let frame = std::task::ready!(Pin::new(&mut self.body).poll_frame(cx));
        match &frame {
            Some(Ok(frame)) => {
                if let Some(data) = frame.data_ref() {
                    self.access.bytes += data.len() as u64;
                }
                // Hyper can stop polling as soon as it has the advertised body length.
                if self.body.is_end_stream() || self.expected == Some(self.access.bytes) {
                    self.access.outcome = "completed";
                }
            }
            Some(Err(_)) => self.access.outcome = "failed",
            None => self.access.outcome = "completed",
        }
        Poll::Ready(frame)
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use futures_util::stream;
    use serde_json::Value;
    use std::io;

    #[test]
    fn distinguishes_an_abandoned_response_from_a_failed_body() {
        let (_guard, rows) = crate::logging::capture();
        let request = Request::new(Body::empty());
        for fail in [false, true] {
            let mut access = Access::new(&request, Uuid::new_v4());
            access.status = 206;
            let body = Body::from_stream(stream::iter([
                Ok(Bytes::from_static(b"abc")),
                Err(io::Error::other("short read")),
            ]));
            let mut response = Counted {
                body,
                access,
                expected: Some(8),
            };
            let mut context = Context::from_waker(futures_util::task::noop_waker_ref());
            assert!(matches!(
                Pin::new(&mut response).poll_frame(&mut context),
                Poll::Ready(Some(Ok(_)))
            ));
            if fail {
                assert!(matches!(
                    Pin::new(&mut response).poll_frame(&mut context),
                    Poll::Ready(Some(Err(_)))
                ));
            }
            drop(response);
            let log: Value = serde_json::from_str(&rows.try_recv().unwrap().unwrap()).unwrap();
            assert_eq!(log["outcome"], if fail { "failed" } else { "disconnected" });
            assert_eq!(log["body_bytes_sent"], 3);
        }
        assert!(rows.try_recv().is_err());
    }
}
