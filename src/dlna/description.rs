use super::xml;
use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
};

const BROWSE: &[(&str, &str, &str)] = &[
    ("ObjectID", "in", "ObjectID"),
    ("BrowseFlag", "in", "BrowseFlag"),
    ("Filter", "in", "Filter"),
    ("StartingIndex", "in", "Index"),
    ("RequestedCount", "in", "Count"),
    ("SortCriteria", "in", "SortCriteria"),
    ("Result", "out", "Result"),
    ("NumberReturned", "out", "Count"),
    ("TotalMatches", "out", "Count"),
    ("UpdateID", "out", "UpdateID"),
];
const CONNECTION_INFO: &[(&str, &str, &str)] = &[
    ("ConnectionID", "in", "ConnectionID"),
    ("RcsID", "out", "RcsID"),
    ("AVTransportID", "out", "AVTransportID"),
    ("ProtocolInfo", "out", "ProtocolInfo"),
    ("PeerConnectionManager", "out", "ConnectionManager"),
    ("PeerConnectionID", "out", "ConnectionID"),
    ("Direction", "out", "Direction"),
    ("Status", "out", "ConnectionStatus"),
];

fn action(name: &str, arguments: &[(&str, &str, &str)]) -> String {
    let args = arguments.iter().map(|(key, direction, variable)| {
        let related = if matches!(*variable, "SystemUpdateID" | "SearchCapabilities" | "SortCapabilities" | "SourceProtocolInfo" | "SinkProtocolInfo" | "CurrentConnectionIDs") {
            variable.to_string()
        } else { format!("A_ARG_TYPE_{variable}") };
        format!("<argument><name>{key}</name><direction>{direction}</direction><relatedStateVariable>{related}</relatedStateVariable></argument>")
    }).collect::<String>();
    format!("<action><name>{name}</name><argumentList>{args}</argumentList></action>")
}

fn variable(name: &str, kind: &str) -> String {
    let evented = if matches!(
        name,
        "SystemUpdateID" | "SourceProtocolInfo" | "SinkProtocolInfo" | "CurrentConnectionIDs"
    ) {
        "yes"
    } else {
        "no"
    };
    let values = match name {
        "A_ARG_TYPE_BrowseFlag" => &["BrowseMetadata", "BrowseDirectChildren"][..],
        "A_ARG_TYPE_Direction" => &["Input", "Output"],
        "A_ARG_TYPE_ConnectionStatus" => &[
            "OK",
            "ContentFormatMismatch",
            "InsufficientBandwidth",
            "UnreliableChannel",
            "Unknown",
        ],
        _ => &[],
    };
    let allowed = if values.is_empty() {
        String::new()
    } else {
        format!(
            "<allowedValueList>{}</allowedValueList>",
            values
                .iter()
                .map(|v| format!("<allowedValue>{v}</allowedValue>"))
                .collect::<String>()
        )
    };
    format!(
        r#"<stateVariable sendEvents="{evented}"><name>{name}</name><dataType>{kind}</dataType>{allowed}</stateVariable>"#
    )
}

pub async fn schema(Path(service): Path<String>) -> Response {
    let (actions, variables) = match service.as_str() {
        "ContentDirectory" => (
            vec![
                action("Browse", BROWSE),
                action("GetSystemUpdateID", &[("Id", "out", "SystemUpdateID")]),
                action(
                    "GetSearchCapabilities",
                    &[("SearchCaps", "out", "SearchCapabilities")],
                ),
                action(
                    "GetSortCapabilities",
                    &[("SortCaps", "out", "SortCapabilities")],
                ),
            ],
            vec![
                ("SystemUpdateID", "ui4"),
                ("SearchCapabilities", "string"),
                ("SortCapabilities", "string"),
                ("A_ARG_TYPE_ObjectID", "string"),
                ("A_ARG_TYPE_BrowseFlag", "string"),
                ("A_ARG_TYPE_Filter", "string"),
                ("A_ARG_TYPE_Index", "ui4"),
                ("A_ARG_TYPE_Count", "ui4"),
                ("A_ARG_TYPE_SortCriteria", "string"),
                ("A_ARG_TYPE_Result", "string"),
                ("A_ARG_TYPE_UpdateID", "ui4"),
            ],
        ),
        "ConnectionManager" => (
            vec![
                action("GetCurrentConnectionInfo", CONNECTION_INFO),
                action(
                    "GetProtocolInfo",
                    &[
                        ("Source", "out", "SourceProtocolInfo"),
                        ("Sink", "out", "SinkProtocolInfo"),
                    ],
                ),
                action(
                    "GetCurrentConnectionIDs",
                    &[("ConnectionIDs", "out", "CurrentConnectionIDs")],
                ),
            ],
            vec![
                ("SourceProtocolInfo", "string"),
                ("SinkProtocolInfo", "string"),
                ("CurrentConnectionIDs", "string"),
                ("A_ARG_TYPE_ConnectionID", "i4"),
                ("A_ARG_TYPE_RcsID", "i4"),
                ("A_ARG_TYPE_AVTransportID", "i4"),
                ("A_ARG_TYPE_ProtocolInfo", "string"),
                ("A_ARG_TYPE_ConnectionManager", "string"),
                ("A_ARG_TYPE_Direction", "string"),
                ("A_ARG_TYPE_ConnectionStatus", "string"),
            ],
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let variables = variables
        .into_iter()
        .map(|(name, kind)| variable(name, kind))
        .collect::<String>();
    xml(format!(
        r#"<scpd xmlns="urn:schemas-upnp-org:service-1-0"><specVersion><major>1</major><minor>0</minor></specVersion><actionList>{}</actionList><serviceStateTable>{variables}</serviceStateTable></scpd>"#,
        actions.join("")
    ))
}
