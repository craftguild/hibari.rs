use crate::{
    catalog::Item,
    codec::{self, Encoding},
    config::Profile,
};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    io::{self, SeekFrom, Write},
    path::Path,
};

#[derive(Clone, Copy)]
pub struct Media<'a> {
    pub item: &'a Item,
    pub encoding: Encoding,
}

#[derive(Clone, Serialize)]
pub struct Output {
    pub mime: String,
    pub size: Option<usize>,
    pub bitrate: Option<u32>,
    pub video: bool,
}

impl<'a> Media<'a> {
    pub fn new(item: &'a Item, encoding: impl Into<Encoding>) -> Self {
        Self {
            item,
            encoding: encoding.into(),
        }
    }

    pub fn playback(item: &'a Item, audio: Profile, audio_only: bool) -> Self {
        let profile = match (item.video.is_empty(), audio_only, audio) {
            (false, false, _) => Profile::Original,
            (false, true, Profile::Original) => Profile::Mp3,
            _ => audio,
        };
        Self::new(item, profile)
    }

    pub fn available(self) -> bool {
        self.encoding == Encoding::Original || self.item.convertible
    }

    pub fn advertised(self, audio: Profile) -> bool {
        self.encoding == Encoding::Original
            || self.encoding == Self::playback(self.item, audio, true).encoding
    }

    pub fn mime(self) -> &'a str {
        self.encoding.profile().mime(&self.item.mime)
    }

    pub fn direct_size(self) -> Option<usize> {
        (self.encoding == Encoding::Original).then_some(self.item.bytes as usize)
    }

    pub fn output(self, size: Option<usize>) -> Output {
        Output {
            mime: self.mime().to_owned(),
            size,
            bitrate: self.encoding.target_bitrate(),
            video: self.direct_size().is_some() && !self.item.video.is_empty(),
        }
    }

    pub fn origin(self, offset: usize) -> usize {
        self.direct_size().map_or(0, |_| offset)
    }

    pub(super) fn read(
        self,
        start: usize,
        mut file: impl symphonia::core::io::MediaSource + 'static,
        mut sink: impl Write,
    ) -> Result<()> {
        if self.direct_size().is_some() {
            file.seek(SeekFrom::Start(start as u64))?;
            io::copy(&mut file, &mut sink)?;
            return Ok(());
        }
        ensure!(self.item.convertible, "unsupported conversion");
        codec::transcode_as(file, Path::new(&self.item.path), self.encoding, sink)
    }
}
