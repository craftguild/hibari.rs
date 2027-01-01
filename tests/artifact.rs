mod common;
#[path = "common/server.rs"]
mod server;
use server::Server;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};

#[tokio::test]
#[ignore = "requires the engine-selected artifact"]
async fn isolated_binary_plays_flac_without_external_tools() {
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(".craftguild/hibari/receipt.json").unwrap()).unwrap();
    let path = PathBuf::from(receipt["context"]["output"].as_str().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("hibari");
    fs::copy(&path, &binary).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(fs::read(&binary).unwrap())),
        receipt["outputs"]["hibari"]
    );
    let run = |args: &[&str]| {
        let result = Command::new(&binary)
            .args(args)
            .env_clear()
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(result.status.success());
        result.stdout
    };
    let help = run(&["--help"]);
    let version = run(&["--version"]);
    assert_eq!(run(&[]), help);
    assert_eq!(run(&["-V"]), version);
    for output in [help, version] {
        assert!(output.starts_with(include_bytes!("../assets/banner.txt")));
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("craftguild/hibari.rs")
        );
    }
    assert_eq!(
        run(&["sbom"]),
        fs::read(receipt["prepared"]["sbom"].as_str().unwrap()).unwrap()
    );
    assert!(
        String::from_utf8(run(&["licenses"]))
            .unwrap()
            .contains("LAME")
    );
    let server = Server::start(&binary).await;
    assert!(
        reqwest::get(format!("{}/device.xml", server.dlna))
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let response = reqwest::get(&server.ui).await.unwrap();
    let policy = response.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(policy.contains("script-src 'self' 'wasm-unsafe-eval'"));
    assert!(!policy.contains("'unsafe-eval'"));
    let page = response.text().await.unwrap();
    assert!(page.contains("<title>hibari.rs</title>"));
    for (name, expected) in [
        (
            "style.css",
            include_bytes!("../.generated/style.css").as_slice(),
        ),
        ("app.js", include_bytes!("../.generated/app.js").as_slice()),
        (
            "eq-worklet.js",
            include_bytes!("../.generated/eq-worklet.js").as_slice(),
        ),
        (
            "eq.wasm",
            include_bytes!("../.generated/eq.wasm").as_slice(),
        ),
        (
            "ibm-plex-sans.woff2",
            include_bytes!("../.generated/ibm-plex-sans.woff2").as_slice(),
        ),
    ] {
        let response = reqwest::get(format!("{}/{name}", server.ui))
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        if name == "eq.wasm" {
            assert_eq!(response.headers()["content-type"], "application/wasm");
            let wasm_sbom = fs::read(".craftguild/hibari-eq-wasm/bom.json").unwrap();
            assert!(
                expected
                    .windows(wasm_sbom.len())
                    .any(|bytes| bytes == wasm_sbom)
            );
        }
        let bytes = response.bytes().await.unwrap();
        assert_eq!(bytes.as_ref(), expected);
    }
    let stylesheet = include_str!("../.generated/style.css");
    let mut faces = 0;
    for name in stylesheet.split("url(/fonts/").skip(1) {
        let name = name.split_once(')').unwrap().0;
        let face = reqwest::get(format!("{}/fonts/{name}", server.ui))
            .await
            .unwrap();
        assert_eq!(face.headers()["content-type"], "font/woff2");
        assert_eq!(
            face.bytes().await.unwrap().as_ref(),
            fs::read(format!(".generated/{name}")).unwrap()
        );
        faces += 1;
    }
    assert!(faces > 0);
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let url = format!(
        "{}/media/{}/{}/mp3",
        server.ui,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let audio = reqwest::get(url)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert!((48000..50000).contains(&audio.len()));
}
