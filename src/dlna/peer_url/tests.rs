use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

#[tokio::test]
async fn accepts_a_complete_reply_when_the_peer_closes_the_connection() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            assert!(stream.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\nname")
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
    });
    let url =
        PeerUrl::from_peer(&format!("http://{address}/device.xml"), address, address).unwrap();
    let body = url
        .request(
            Method::GET,
            HeaderMap::new(),
            Bytes::new(),
            Duration::from_secs(2),
            Some(16),
        )
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"name");
    server.await.unwrap();
}
