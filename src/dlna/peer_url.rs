use anyhow::{Result, ensure};
use axum::http::{HeaderMap, Method, Request, header};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::net::TcpSocket;

/// An HTTP endpoint explicitly tied to the peer that announced it.
#[derive(Clone)]
pub(super) struct PeerUrl {
    pub(super) target: SocketAddr,
    pub(super) source: SocketAddr,
    authority: String,
    path: String,
}

impl PeerUrl {
    pub fn from_peer(value: &str, mut peer: SocketAddr, mut source: SocketAddr) -> Option<Self> {
        let url = reqwest::Url::parse(value).ok()?;
        if url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let host = url.host_str()?;
        let literal = host
            .strip_prefix('[')
            .and_then(|text| text.strip_suffix(']'))
            .unwrap_or(host);
        if literal.parse::<IpAddr>().ok()? != peer.ip() {
            return None;
        }
        if matches!(peer, SocketAddr::V6(addr) if addr.ip().is_unicast_link_local() && addr.scope_id() == 0)
        {
            return None;
        }
        peer.set_port(url.port_or_known_default()?);
        source.set_port(0);
        let authority = SocketAddr::new(peer.ip(), peer.port()).to_string();
        let mut path = url.path().to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        Some(Self {
            target: peer,
            source,
            authority,
            path,
        })
    }

    pub async fn request(
        &self,
        method: Method,
        headers: HeaderMap,
        body: Bytes,
        timeout: Duration,
        response_limit: Option<usize>,
    ) -> Result<Bytes> {
        tokio::time::timeout(timeout, async {
            let socket = if self.source.is_ipv6() {
                TcpSocket::new_v6()?
            } else {
                TcpSocket::new_v4()?
            };
            socket.bind(self.source)?;
            let stream = socket.connect(self.target).await?;
            let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
            let request = async {
                let mut request = Request::builder()
                    .method(method)
                    .uri(&self.path)
                    .body(Full::new(body))?;
                *request.headers_mut() = headers;
                request
                    .headers_mut()
                    .insert(header::HOST, self.authority.parse()?);
                let response = sender.send_request(request).await?;
                ensure!(
                    response.status().is_success(),
                    "UPnP peer returned {}",
                    response.status()
                );
                match response_limit {
                    Some(limit) => Ok(Limited::new(response.into_body(), limit)
                        .collect()
                        .await
                        .map_err(anyhow::Error::from_boxed)?
                        .to_bytes()),
                    None => Ok(Bytes::new()),
                }
            };
            tokio::pin!(connection, request);
            tokio::select! {
                biased;
                result = &mut request => result,
                closed = &mut connection => {
                    closed?;
                    request.await
                }
            }
        })
        .await?
    }
}

#[cfg(test)]
mod tests;
