use super::*;

#[test]
fn generated_config_has_service_tables() {
    let defaults = Config::default();
    let text = toml::to_string_pretty(&defaults).unwrap();
    let generated: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(generated["audio"].as_str(), Some("mp3"));
    assert_eq!(generated["scan_seconds"].as_integer(), Some(300));
    assert_eq!(generated["buffer_mib"].as_integer(), Some(256));
    assert_eq!(generated["dlna"]["name"].as_str(), Some("hibari"));
    assert_eq!(generated["dlna"]["port"].as_integer(), Some(8200));
    assert_eq!(generated["dlna"]["discovery"].as_bool(), Some(true));
    assert_eq!(generated["ui"]["port"].as_integer(), Some(8201));
    let decoded: Config = toml::from_str(&text).unwrap();
    net::validate(&decoded).unwrap();
}

#[test]
fn omitted_and_partial_sections_use_default_listeners() {
    let config: Config = toml::from_str("[dlna]\nname = 'Living Room'").unwrap();
    let expected = ["127.0.0.1:0".parse().unwrap(), "[::1]:0".parse().unwrap()];
    let dlna = net::dlna_bindings(&config.dlna).unwrap();
    let ui = net::ui_bindings(&config.ui).unwrap();
    assert_eq!(dlna.addresses().unwrap(), expected);
    assert_eq!(ui.addresses().unwrap(), expected);
    assert_eq!(config.dlna.name, "Living Room");
    assert_eq!(config.dlna.port, 8200);
    assert_eq!(config.ui.port, 8201);
    assert!(dlna.optional && ui.optional);
}

#[test]
fn explicit_bindings_determine_each_services_address_families() {
    let config: Config = toml::from_str(
        r#"
[dlna]
bind = ["0.0.0.0"]

[ui]
bind = ["::1"]
port = 8202
"#,
    )
    .unwrap();
    let dlna = net::dlna_bindings(&config.dlna).unwrap();
    let ui = net::ui_bindings(&config.ui).unwrap();
    assert_eq!(dlna.addresses().unwrap(), ["0.0.0.0:0".parse().unwrap()]);
    assert_eq!(ui.addresses().unwrap(), ["[::1]:0".parse().unwrap()]);
    assert!(!dlna.optional && !ui.optional);
    assert_eq!(config.ui.port, 8202);
}

#[test]
fn dlna_interface_resolution_is_separate_from_ui_configuration() {
    let config: Config = toml::from_str(
        r#"dlna.bind = ["fe80::1%hibari-no-if"]
ui.bind = ["::1"]"#,
    )
    .unwrap();
    net::validate(&config).unwrap();
    assert_eq!(
        net::ui_bindings(&config.ui).unwrap().addresses().unwrap(),
        ["[::1]:0".parse().unwrap()]
    );
    let error = net::dlna_bindings(&config.dlna)
        .unwrap()
        .addresses()
        .unwrap_err();
    assert_eq!(error.to_string(), "unknown bind interface: hibari-no-if");
}
