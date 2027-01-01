use super::Encoding;
use anyhow::{Context, Result, ensure};
use mp3lame_encoder::{Builder, FlushGap, InterleavedPcm, VbrMode};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use rubato::{FftFixedIn, Resampler};
use std::io::Write;

const RATE: usize = 48000;
const CHUNK: usize = 1024;
pub struct Encoder<W: Write> {
    sink: W,
    output: Output,
    input_rate: usize,
    resampler: Option<FftFixedIn<f32>>,
    input: [Vec<f32>; 2],
    frames: usize,
    written: usize,
    delay: usize,
}

enum Output {
    Mp3(mp3lame_encoder::Encoder),
    Opus(Box<Opus>),
}

impl<W: Write> Encoder<W> {
    pub fn new(encoding: Encoding, mut sink: W) -> Result<Self> {
        let output = match encoding {
            Encoding::Original => anyhow::bail!("original media requires no encoder"),
            Encoding::Opus { kbps, variable } => {
                Output::Opus(Box::new(Opus::new(&mut sink, kbps, variable)?))
            }
            Encoding::Mp3Fixed(_) | Encoding::Mp3Variable(_) => {
                let builder = Builder::new()
                    .context("MP3 encoder allocation")?
                    .with_num_channels(2)?
                    .with_sample_rate(RATE as u32)?
                    .with_to_write_vbr_tag(false)?;
                let builder = match encoding {
                    Encoding::Mp3Fixed(kbps) => builder
                        .with_vbr_mode(VbrMode::Off)?
                        .with_brate(Encoding::mp3_bitrate(kbps).context("invalid bitrate")?)?,
                    Encoding::Mp3Variable(level) => builder
                        .with_vbr_mode(VbrMode::Mtrh)?
                        .with_vbr_quality(Encoding::mp3_quality(level))?,
                    _ => unreachable!(),
                };
                Output::Mp3(builder.build()?)
            }
        };
        Ok(Self {
            sink,
            output,
            input_rate: 0,
            resampler: None,
            input: Default::default(),
            frames: 0,
            written: 0,
            delay: 0,
        })
    }

    pub fn push(&mut self, samples: &[f32], channels: usize, rate: u32) -> Result<()> {
        ensure!(
            (1..=8).contains(&channels) && (8000..=384000).contains(&rate),
            "unsupported audio layout"
        );
        if self.input_rate == 0 {
            self.input_rate = rate as usize;
            if self.input_rate != RATE {
                let resampler = FftFixedIn::new(self.input_rate, RATE, CHUNK, 2, 2)?;
                self.delay = resampler.output_delay();
                self.resampler = Some(resampler);
            }
        }
        ensure!(self.input_rate == rate as usize, "sample rate changed");
        for frame in samples.chunks_exact(channels) {
            let mut left = frame[0];
            let mut right = frame[1 % channels];
            if channels > 2 {
                let center = frame[2] * 0.707;
                left += center;
                right += center;
                for (index, value) in frame[3..].iter().enumerate() {
                    if index % 2 == 0 {
                        left += value * 0.5;
                    } else {
                        right += value * 0.5;
                    }
                }
            }
            self.input[0].push(left.clamp(-1.0, 1.0));
            self.input[1].push(right.clamp(-1.0, 1.0));
            self.frames += 1;
            if self.input[0].len() == CHUNK {
                self.flush_input(false)?;
            }
        }
        Ok(())
    }

    fn flush_input(&mut self, last: bool) -> Result<()> {
        let output = if let Some(resampler) = &mut self.resampler {
            if last {
                let input = (!self.input[0].is_empty()).then_some(&self.input[..]);
                resampler.process_partial(input, None)?
            } else {
                resampler.process(&self.input, None)?
            }
        } else {
            self.input.to_vec()
        };
        self.input.iter_mut().for_each(Vec::clear);
        let start = self.delay.min(output[0].len());
        self.delay -= start;
        let target = self.frames * RATE / self.input_rate;
        let count = (output[0].len() - start).min(target - self.written);
        if count == 0 {
            return Ok(());
        }
        let mut samples = Vec::with_capacity(count * 2);
        for (left, right) in output[0][start..start + count]
            .iter()
            .zip(&output[1][start..start + count])
        {
            samples.extend([*left, *right]);
        }
        self.written += count;
        match &mut self.output {
            Output::Mp3(encoder) => {
                let mut bytes =
                    Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(count));
                encoder.encode_to_vec(InterleavedPcm(&samples), &mut bytes)?;
                self.sink.write_all(&bytes)?;
            }
            Output::Opus(encoder) => encoder.write(&mut self.sink, &samples, false)?,
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        ensure!(self.frames > 0, "empty audio");
        self.flush_input(true)?;
        while self.written < self.frames * RATE / self.input_rate {
            self.flush_input(true)?;
        }
        match &mut self.output {
            Output::Mp3(encoder) => {
                let mut bytes = Vec::with_capacity(8192);
                encoder.flush_to_vec::<FlushGap>(&mut bytes)?;
                self.sink.write_all(&bytes)?;
            }
            Output::Opus(encoder) => encoder.write(&mut self.sink, &[], true)?,
        }
        self.sink.flush()?;
        Ok(())
    }
}

struct Opus {
    encoder: opus::Encoder,
    ogg: PacketWriter<'static, Vec<u8>>,
    samples: Vec<f32>,
    lookahead: usize,
    frames: u64,
    granule: u64,
}

impl Opus {
    fn new(sink: &mut impl Write, kbps: u16, variable: bool) -> Result<Self> {
        let mut encoder = opus::Encoder::new(
            RATE as u32,
            opus::Channels::Stereo,
            opus::Application::Audio,
        )?;
        encoder.set_bitrate(opus::Bitrate::Bits(i32::from(kbps) * 1000))?;
        encoder.set_vbr(variable)?;
        let lookahead = encoder.get_lookahead()? as usize;
        let mut header = b"OpusHead\x01\x02".to_vec();
        header.extend((lookahead as u16).to_le_bytes());
        header.extend((RATE as u32).to_le_bytes());
        header.extend([0, 0, 0]);
        let mut ogg = PacketWriter::new(Vec::new());
        ogg.write_packet(header, 1, PacketWriteEndInfo::EndPage, 0)?;
        ogg.write_packet(
            b"OpusTags\x06\0\0\0hibari\0\0\0\0".to_vec(),
            1,
            PacketWriteEndInfo::EndPage,
            0,
        )?;
        sink.write_all(ogg.inner())?;
        ogg.inner_mut().clear();
        Ok(Self {
            encoder,
            ogg,
            samples: Vec::new(),
            lookahead,
            frames: 0,
            granule: 0,
        })
    }

    fn write(&mut self, sink: &mut impl Write, samples: &[f32], finish: bool) -> Result<()> {
        self.samples.extend_from_slice(samples);
        self.frames += (samples.len() / 2) as u64;
        if finish {
            let length = (self.samples.len() + self.lookahead * 2).next_multiple_of(1920);
            self.samples.resize(length, 0.0);
        }
        while self.samples.len() >= 1920 {
            let mut packet = vec![0; 4000];
            let len = self
                .encoder
                .encode_float(&self.samples[..1920], &mut packet)?;
            self.samples.drain(..1920);
            packet.truncate(len);
            self.granule += 960;
            let last = finish && self.samples.is_empty();
            let end = if last {
                PacketWriteEndInfo::EndStream
            } else if self.granule.is_multiple_of(9600) {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            let position = if last {
                self.frames + self.lookahead as u64
            } else {
                self.granule
            };
            self.ogg.write_packet(packet, 1, end, position)?;
            sink.write_all(self.ogg.inner())?;
            self.ogg.inner_mut().clear();
        }
        Ok(())
    }
}
