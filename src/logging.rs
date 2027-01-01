use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value};
use std::{
    fmt,
    io::{self, Write},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context, prelude::*};

pub struct Logs {
    sender: Sender<Option<String>>,
    writer: JoinHandle<()>,
}

impl Logs {
    pub fn finish(self) {
        // The global subscriber outlives the runtime, so explicitly drain the queue.
        let _ = self.sender.send(None);
        let _ = self.writer.join();
    }
}

pub fn start(component: &'static str) -> Logs {
    let (sender, receiver) = mpsc::channel::<Option<String>>();
    let writer = thread::spawn(move || {
        let mut stdout = io::stdout().lock();
        while let Ok(Some(line)) = receiver.recv() {
            if stdout.write_all(line.as_bytes()).is_err() {
                break;
            }
        }
        let _ = stdout.flush();
    });
    tracing_subscriber::registry()
        .with(Json {
            component,
            sender: sender.clone(),
        })
        .init();
    Logs { sender, writer }
}

struct Json {
    component: &'static str,
    sender: Sender<Option<String>>,
}

pub(crate) enum Kind {
    Access,
    Service,
    Catalog,
    Discovery,
    Dlna,
    Playback,
    Media,
    Transcode,
    Prefetch,
    Dependency,
}

impl Kind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Service => "service",
            Self::Catalog => "catalog",
            Self::Discovery => "discovery",
            Self::Dlna => "dlna",
            Self::Playback => "playback",
            Self::Media => "media",
            Self::Transcode => "transcode",
            Self::Prefetch => "prefetch",
            Self::Dependency => "dependency",
        }
    }
}

// The dedicated field identifies application events independently of Rust module paths.
macro_rules! record {
    ($level:ident, $kind:ident, $event:expr, $($fields:tt)+) => {
        tracing::event!(
            tracing::Level::$level,
            hibari_kind = $crate::logging::Kind::$kind.as_str(),
            event = $event,
            $($fields)+
        )
    };
}
pub(crate) use record;

#[cfg(test)]
pub(crate) fn capture() -> (
    tracing::subscriber::DefaultGuard,
    mpsc::Receiver<Option<String>>,
) {
    let (sender, receiver) = mpsc::channel();
    let subscriber = tracing_subscriber::registry().with(Json {
        component: "server",
        sender,
    });
    (tracing::subscriber::set_default(subscriber), receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_categories_follow_explicit_event_fields() {
        let (_guard, rows) = capture();
        record!(INFO, Catalog, "updated", revision = 4, "Catalog updated");
        record!(DEBUG, Service, "debug", "Debug message");
        tracing::info!(target: "dependency", "Hidden");
        tracing::warn!(target: "dependency", kind = "internal", "Dependency warning");
        let events: Vec<Value> = rows
            .try_iter()
            .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["kind"], "catalog");
        assert_eq!(events[0]["revision"], 4);
        assert_eq!(events[1]["kind"], "dependency");
        assert_eq!(events[1]["level"], "WARN");
    }
}

impl<S: Subscriber> Layer<S> for Json {
    fn enabled(&self, metadata: &tracing::Metadata<'_>, _: Context<'_, S>) -> bool {
        let limit = if metadata.fields().field("hibari_kind").is_some() {
            Level::INFO
        } else {
            Level::WARN
        };
        metadata.level() <= &limit
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let metadata = event.metadata();
        let mut fields = Fields::default();
        event.record(&mut fields);
        let fields = &mut fields.0;
        let target = fields
            .remove("log.target")
            .unwrap_or_else(|| metadata.target().into());
        let category = fields
            .remove("hibari_kind")
            .unwrap_or_else(|| Kind::Dependency.as_str().into());
        fields.retain(|key, _| !key.starts_with("log."));
        fields.insert(
            "timestamp".into(),
            Utc::now()
                .to_rfc3339_opts(SecondsFormat::Millis, true)
                .into(),
        );
        fields.insert("component".into(), self.component.into());
        fields.insert("level".into(), metadata.level().as_str().into());
        fields.insert("kind".into(), category);
        fields.insert("target".into(), target);
        fields.entry("event").or_insert_with(|| "message".into());
        fields.entry("message").or_insert_with(|| "".into());
        let mut line = Value::Object(std::mem::take(fields)).to_string();
        line.push('\n');
        let _ = self.sender.send(Some(line));
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().into(), value.into());
    }
}
