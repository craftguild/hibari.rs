use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub struct Server {
    pub root: TempDir,
    pub dlna: String,
    pub ui: String,
    processes: Vec<Child>,
    readers: Vec<JoinHandle<()>>,
    pub logs: Arc<Mutex<Vec<Value>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Server {
    pub async fn start(binary: &Path) -> Self {
        Self::start_with_audio(binary, "mp3").await
    }

    pub async fn start_with_audio(binary: &Path, audio: &str) -> Self {
        Self::start_with_config(binary, &format!("audio='{audio}'")).await
    }

    pub async fn start_with_config(binary: &Path, settings: &str) -> Self {
        let server = Self::start_with_setup(binary, |_| settings.to_owned()).await;
        server.wait_for(1).await;
        server
    }

    pub async fn start_with_setup(binary: &Path, setup: impl FnOnce(&Path) -> String) -> Self {
        Self::start_with_network(binary, r#"dlna.bind = ["127.0.0.1"]"#, setup).await
    }

    pub async fn start_with_network(
        binary: &Path,
        network: &str,
        setup: impl FnOnce(&Path) -> String,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let music = root.path().join("Music");
        let config = root.path().join(".config/hibari");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir(&music).unwrap();
        fs::write(music.join("A & B.flac"), crate::common::flac(2)).unwrap();
        let settings = setup(root.path());
        let mut server = Self {
            root,
            dlna: String::new(),
            ui: String::new(),
            processes: vec![],
            readers: vec![],
            logs: Default::default(),
        };
        fs::write(
            config.join("config.toml"),
            format!(
                "{network}\ndlna.port=0\nui.port=0\ndlna.discovery=false\nbuffer_mib=1\n{settings}\n"
            ),
        )
        .unwrap();
        server.launch_services(binary);
        server
    }

    #[allow(dead_code)]
    pub fn restart(&mut self, binary: &Path) {
        self.stop();
        self.launch_services(binary);
    }

    fn launch_services(&mut self, binary: &Path) {
        self.dlna = self
            .launch(binary, "server", "device_url")
            .strip_suffix("/device.xml")
            .unwrap()
            .to_owned();
        self.ui = self.launch(binary, "ui", "url");
    }

    fn stop(&mut self) {
        for mut child in self.processes.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
        for reader in self.readers.drain(..) {
            reader.join().unwrap();
        }
    }

    fn launch(&mut self, binary: &Path, command: &'static str, field: &'static str) -> String {
        let mut child = Command::new(binary)
            .arg(command)
            .env_clear()
            .env("HOME", self.root.path())
            .env("PATH", "")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        self.processes.push(child);
        let (sender, receiver) = std::sync::mpsc::channel();
        let logs = self.logs.clone();
        self.readers.push(std::thread::spawn(move || {
            let mut ready = false;
            for line in BufReader::new(stdout).lines() {
                let log: Value =
                    serde_json::from_str(&line.unwrap()).expect("one JSON log per line");
                assert_eq!(log["component"], command);
                if !ready
                    && log["event"] == "listening"
                    && let Some(url) = log[field].as_str()
                {
                    let _ = sender.send(url.to_owned());
                    ready = true;
                }
                logs.lock().unwrap().push(log);
            }
        }));
        receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("missing listener address")
    }

    pub async fn graphql(&self, query: &str, variables: Value) -> Value {
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("{}/graphql", self.ui))
            .json(&json!({"query":query, "variables":variables}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert!(response.get("errors").is_none(), "{response}");
        response["data"].clone()
    }

    pub async fn wait_for(&self, count: usize) -> Value {
        let start = Instant::now();
        loop {
            let query = r#"{ library(input:{search:"",page:0,musicOnly:false}) { revision total items { id version title video hasCover } } }"#;
            let library = self.graphql(query, json!({})).await;
            if library["library"]["total"] == count {
                return library["library"].clone();
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "server did not report {count} items"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
