use crate::{
    config::Profile,
    net::{self, TcpConnection},
    server::App,
};
use axum::{
    Extension, Router,
    body::Bytes,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};

pub(crate) mod addresses;
mod description;
mod directory;
pub mod discovery;
pub mod events;
mod peer_url;

const DIRECTORY: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
const CONNECTION: &str = "urn:schemas-upnp-org:service:ConnectionManager:1";
const DEVICE: &str = "urn:schemas-upnp-org:device:MediaServer:1";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/device.xml", get(device))
        .route("/library.m3u", get(playlist))
        .route("/scpd/{service}", get(description::schema))
        .route("/control/{service}", post(control))
        .route("/event/{service}", axum::routing::any(events::subscribe))
}

pub async fn playlist(
    State(app): State<App>,
    client: Option<Extension<ConnectInfo<TcpConnection>>>,
    headers: HeaderMap,
) -> Response {
    if let Some(Extension(ConnectInfo(connection))) = client {
        app.peers.client(connection.peer, &headers, false);
    }
    (
        [
            (header::CONTENT_TYPE, "audio/x-mpegurl; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        directory::playlist(&app),
    )
        .into_response()
}

fn xml(content: String) -> Response {
    ([(header::CONTENT_TYPE, "text/xml; charset=utf-8")], content).into_response()
}

fn escaped(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn features(profile: Profile, seekable: bool) -> String {
    let name = if profile == Profile::Mp3 {
        "DLNA.ORG_PN=MP3;"
    } else {
        ""
    };
    let op = if seekable { "01" } else { "00" };
    let ci = u8::from(profile != Profile::Original);
    format!(
        "{name}DLNA.ORG_OP={op};DLNA.ORG_CI={ci};DLNA.ORG_FLAGS=01700000000000000000000000000000"
    )
}

async fn device(
    State(app): State<App>,
    ConnectInfo(connection): ConnectInfo<TcpConnection>,
    headers: HeaderMap,
) -> Response {
    let Some(base) = connection.local.map(net::base) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    app.peers.client(connection.peer, &headers, false);
    let services = [("ContentDirectory", DIRECTORY), ("ConnectionManager", CONNECTION)].map(|(name,service)| format!(
        "<service><serviceType>{service}</serviceType><serviceId>urn:upnp-org:serviceId:{name}</serviceId><SCPDURL>/scpd/{name}</SCPDURL><controlURL>/control/{name}</controlURL><eventSubURL>/event/{name}</eventSubURL></service>"
    )).join("");
    xml(format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0" xmlns:dlna="urn:schemas-dlna-org:device-1-0">
<specVersion><major>1</major><minor>0</minor></specVersion>
<URLBase>{}/</URLBase><device><deviceType>{DEVICE}</deviceType><friendlyName>{}</friendlyName>
<manufacturer>CraftGuild</manufacturer><modelName>hibari.rs</modelName><modelNumber>{}</modelNumber>
<UDN>uuid:{}</UDN><dlna:X_DLNADOC>DMS-1.50</dlna:X_DLNADOC><serviceList>{services}</serviceList></device></root>"#,
        base,
        escaped(&app.config.dlna.name),
        env!("CARGO_PKG_VERSION"),
        app.catalog.uuid
    ))
}

fn fault(code: u16) -> Response {
    let reason = match code {
        401 => "Invalid Action",
        402 => "Invalid Args",
        701 => "No Such Object",
        709 => "Unsupported or invalid sort criteria",
        710 => "No Such Container",
        _ => "Action Failed",
    };
    let mut response = xml(format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0"><errorCode>{code}</errorCode><errorDescription>{reason}</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>"#
    ));
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
}

async fn control(
    State(app): State<App>,
    Path(service): Path<String>,
    ConnectInfo(connection): ConnectInfo<TcpConnection>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    app.peers.client(connection.peer, &headers, false);
    let kind = match service.as_str() {
        "ContentDirectory" => DIRECTORY,
        "ConnectionManager" => CONNECTION,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let Ok(text) = std::str::from_utf8(&body) else {
        return fault(402);
    };
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return fault(402);
    };
    let Some(action) = doc
        .descendants()
        .find(|node| node.has_tag_name(("http://schemas.xmlsoap.org/soap/envelope/", "Body")))
        .and_then(|node| node.children().find(|child| child.is_element()))
    else {
        return fault(402);
    };
    let name = action.tag_name().name();
    if action.tag_name().namespace() != Some(kind) {
        return fault(401);
    }
    let arg = |key: &str| {
        action
            .children()
            .find(|node| node.has_tag_name(key))
            .and_then(|node| node.text())
            .unwrap_or("")
    };
    let library = app.catalog.snapshot();
    let result = match (kind, name) {
        (DIRECTORY, "GetSearchCapabilities") => "<SearchCaps/>".into(),
        (DIRECTORY, "GetSortCapabilities") => "<SortCaps>dc:title</SortCaps>".into(),
        (DIRECTORY, "GetSystemUpdateID") => format!("<Id>{}</Id>", library.revision as u32),
        (DIRECTORY, "Browse") => {
            let Some(base) = connection.local.map(net::base) else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            match directory::browse(&app, &library, &base, arg) {
                Ok(value) => value, Err(code) => return fault(code),
            }
        },
        (CONNECTION, "GetProtocolInfo") => format!("<Source>{}</Source><Sink/>", directory::protocols(&app, &library)),
        (CONNECTION, "GetCurrentConnectionIDs") => "<ConnectionIDs>0</ConnectionIDs>".into(),
        (CONNECTION, "GetCurrentConnectionInfo") if arg("ConnectionID") == "0" => "<RcsID>-1</RcsID><AVTransportID>-1</AVTransportID><ProtocolInfo/><PeerConnectionManager/><PeerConnectionID>-1</PeerConnectionID><Direction>Output</Direction><Status>OK</Status>".into(),
        (CONNECTION, "GetCurrentConnectionInfo") => return fault(706),
        _ => return fault(401),
    };
    xml(format!(
        r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{name}Response xmlns:u="{kind}">{result}</u:{name}Response></s:Body></s:Envelope>"#
    ))
}
