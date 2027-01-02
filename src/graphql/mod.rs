use crate::{
    catalog::{
        Item,
        browse::{Filter, Node, Page},
        scan::Scan,
    },
    codec::{Encoding, Information},
    http::Peer,
    playback::{self, Entry, Settings, Summary, View, traffic::Totals},
    server::App,
};
use chigiri::{FieldContext, FieldError, Id, Input, SubscriptionSource};
use futures_util::StreamExt;
use generated::*;
use tokio_stream::wrappers::WatchStream;
use uuid::Uuid;

mod fields;
mod input;
use input::{id, index, optional, selection, settings};

type Result<T> = std::result::Result<T, FieldError>;

struct Types;
impl SchemaTypes for Types {
    type LibraryPage = Page<Item>;
    type NavigationPage = Page<Node>;
    type NavigationNode = Node;
    type Item = Item;
    type Playback = View;
    type QueuePage = playback::QueuePage;
    type QueueRow = Entry;
    type TrackInformation = Information;
    type Entry = Entry;
    type Prefix = (playback::Prefix, Entry);
    type Updates = (i64, u64);
    type Status = Status;
    type DlnaEndpoint = crate::dlna::addresses::Endpoint;
    type Source = Scan;
    type Session = Summary;
    type Peer = Peer;
    type Traffic = Totals;
}

struct Status {
    start_immediately: bool,
    dlna_endpoints: Vec<crate::dlna::addresses::Endpoint>,
    revision: i64,
    default_profile: String,
    count: usize,
    bytes: u128,
    sources: Vec<Scan>,
    sessions: Vec<Summary>,
    peers: Vec<Peer>,
    traffic: Totals,
}

#[derive(Clone)]
struct Fields(App);

pub fn endpoint(
    app: App,
) -> std::result::Result<chigiri::Endpoint<()>, chigiri::EndpointBuildError> {
    let f = Fields(app);
    let resolvers = Resolvers::<(), Types>::builder(std::convert::identity::<FieldError>)
        .with_query(f.clone())
        .with_mutation(f.clone())
        .with_subscription(f.clone())
        .with_library_page(f.clone())
        .with_navigation_page(f.clone())
        .with_navigation_node(f.clone())
        .with_item(f.clone())
        .with_queue_page(f.clone())
        .with_queue_row(f.clone())
        .with_track_information(f.clone())
        .with_playback(f.clone())
        .with_entry(f.clone())
        .with_prefix(f.clone())
        .with_updates(f.clone())
        .with_status(f.clone())
        .with_dlna_endpoint(f.clone())
        .with_source(f.clone())
        .with_session(f.clone())
        .with_peer(f.clone())
        .with_traffic(f)
        .build();
    chigiri::Endpoint::builder(resolvers)
        .without_context()
        .build()
}

fn invalid() -> FieldError {
    FieldError::public("Invalid request.").code("BAD_USER_INPUT")
}

fn playback_error(error: anyhow::Error) -> FieldError {
    let (code, message) = match error.to_string().as_str() {
        "stale library" => (
            "STALE_LIBRARY",
            "The library changed. Select a track again.",
        ),
        "stale queue" => ("STALE_QUEUE", "The playback queue has changed."),
        "stale position" => ("STALE_POSITION", "The playback position has changed."),
        "empty group" => ("EMPTY_GROUP", "No playable items match this selection."),
        "unsupported selection" => (
            "UNSUPPORTED_AUDIO",
            "Audio conversion is unavailable for this track.",
        ),
        _ => return invalid(),
    };
    FieldError::public(message).code(code)
}

impl QueryResolver<(), Types, FieldError> for Fields {
    async fn library<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryLibraryArgs,
    ) -> Result<Page<Item>> {
        self.0
            .catalog
            .snapshot()
            .library(&selection(args.input)?)
            .map_err(playback_error)
    }

    async fn folders<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryFoldersArgs,
    ) -> Result<Page<Node>> {
        let page = args.page.try_into().map_err(|_| invalid())?;
        let parent = optional(args.parent);
        Ok(self
            .0
            .catalog
            .snapshot()
            .folders(&self.0.config.directories, parent.as_deref(), page))
    }

    async fn artists<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryArtistsArgs,
    ) -> Result<Page<Node>> {
        Ok(self
            .0
            .catalog
            .snapshot()
            .artists(args.page.try_into().map_err(|_| invalid())?))
    }

    async fn status<'a>(&'a self, _: FieldContext<'a, ()>) -> Result<Status> {
        let app = &self.0;
        let library = app.catalog.snapshot();
        Ok(Status {
            start_immediately: app.delivery.start_immediately(),
            dlna_endpoints: app.addresses.endpoints(),
            revision: library.revision,
            default_profile: Encoding::from(app.config.audio).to_string(),
            count: library.items.len(),
            bytes: library.items.values().map(|item| item.bytes as u128).sum(),
            sources: app.status.sources(),
            sessions: app.playback.summaries(),
            peers: app.peers.list(),
            traffic: app.playback.cache.traffic.totals(),
        })
    }

    async fn playback<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryPlaybackArgs,
    ) -> Result<View> {
        self.0
            .playback
            .view(id(args.session)?, id(args.queue)?)
            .map_err(playback_error)
    }

    async fn queue_page<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryQueuePageArgs,
    ) -> Result<playback::QueuePage> {
        self.0
            .playback
            .queue_page(
                &input::queue_ref(args.input)?,
                optional(args.after).map(input::position).transpose()?,
            )
            .map_err(playback_error)
    }

    async fn track_information<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: QueryTrackInformationArgs,
    ) -> Result<Information> {
        let snapshot = self.0.catalog.snapshot();
        let item = snapshot
            .items
            .get(args.id.as_str())
            .filter(|item| item.version == args.version)
            .cloned()
            .ok_or_else(|| playback_error(anyhow::anyhow!("stale library")))?;
        let details = tokio::task::spawn_blocking(move || {
            let file = crate::catalog::scan::open(&item)?;
            crate::codec::information(file, std::path::Path::new(&item.path))
        })
        .await;
        Ok(details
            .ok()
            .and_then(|result| result.ok())
            .unwrap_or_default())
    }
}

impl MutationResolver<(), Types, FieldError> for Fields {
    async fn set_start_immediately<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationSetStartImmediatelyArgs,
    ) -> Result<bool> {
        self.0.delivery.clone().set_start_immediately(args.enabled).await.map_err(|error| {
            crate::logging::record!(WARN, Service, "delivery_settings_save_failed", reason=%error, "Could not save delivery settings");
            FieldError::public("Could not save playlist settings.").code("SETTINGS_UNAVAILABLE")
        })?;
        Ok(args.enabled)
    }

    async fn open_queue<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationOpenQueueArgs,
    ) -> Result<View> {
        let input = args.input;
        let selection = selection(input.selection)?;
        let settings = settings(input.audio, input.shuffle, selection.music_only)?;
        self.0
            .playback
            .open(
                &self.0.catalog,
                playback::Open {
                    session: id(input.session)?,
                    revision: input.revision.parse().map_err(|_| invalid())?,
                    selection,
                    selected: optional(input.selected).map(Id::into_string),
                    settings,
                },
            )
            .map_err(playback_error)
    }

    async fn configure_playback<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationConfigurePlaybackArgs,
    ) -> Result<View> {
        let input = args.input;
        let settings = settings(input.audio, input.shuffle, input.music_only)?;
        self.0
            .playback
            .configure(
                id(input.session)?,
                id(input.queue)?,
                index(input.index)?,
                input::position(input.occurrence)?,
                settings,
            )
            .map_err(playback_error)
    }

    async fn update_playback<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationUpdatePlaybackArgs,
    ) -> Result<View> {
        let session = id(args.input.session.clone())?;
        self.0
            .playback
            .update(session, input::update(args.input)?)
            .map_err(playback_error)
    }

    async fn close_session<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationCloseSessionArgs,
    ) -> Result<bool> {
        Ok(self.0.playback.close(id(args.session)?, id(args.queue)?))
    }

    async fn enqueue<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationEnqueueArgs,
    ) -> Result<View> {
        self.0
            .playback
            .edit(
                &self.0.catalog,
                &input::queue_ref(args.input)?,
                playback::Edit::Enqueue {
                    id: args.id.into_string(),
                    version: args.version,
                },
            )
            .map_err(playback_error)
    }

    async fn enqueue_group<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationEnqueueGroupArgs,
    ) -> Result<View> {
        self.0
            .playback
            .enqueue_group(
                &self.0.catalog,
                &input::queue_ref(args.input)?,
                args.revision.parse().map_err(|_| invalid())?,
                selection(args.selection)?,
            )
            .map_err(playback_error)
    }

    async fn remove_from_queue<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationRemoveFromQueueArgs,
    ) -> Result<View> {
        self.0
            .playback
            .edit(
                &self.0.catalog,
                &input::queue_ref(args.input)?,
                playback::Edit::Remove(input::position(args.occurrence)?),
            )
            .map_err(playback_error)
    }

    async fn jump_to_queue_entry<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        args: MutationJumpToQueueEntryArgs,
    ) -> Result<View> {
        self.0
            .playback
            .edit(
                &self.0.catalog,
                &input::queue_ref(args.input)?,
                playback::Edit::Jump(input::position(args.occurrence)?),
            )
            .map_err(playback_error)
    }
}

impl SubscriptionResolver<(), Types, FieldError> for Fields {
    type UpdatesEvent = u64;

    async fn subscribe_updates<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
    ) -> Result<SubscriptionSource<u64, FieldError>> {
        let source = WatchStream::new(self.0.updates.clone()).map(Ok);
        Ok(
            SubscriptionSource::new(source)
                .with_overflow(chigiri::SubscriptionOverflow::DropOldest),
        )
    }

    async fn resolve_updates_event<'a>(
        &'a self,
        _: FieldContext<'a, ()>,
        event: &'a u64,
    ) -> Result<(i64, u64)> {
        Ok((self.0.catalog.snapshot().revision, *event))
    }
}
