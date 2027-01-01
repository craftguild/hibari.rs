use flacenc::{component::BitRepr, error::Verify};

pub fn flac(seconds: usize) -> Vec<u8> {
    let rate = 44100;
    let samples: Vec<i32> = (0..rate * seconds)
        .map(|i| (f32::sin(i as f32 * 0.05) * 10000.0) as i32)
        .collect();
    let config = flacenc::config::Encoder::default().into_verified().unwrap();
    let source = flacenc::source::MemSource::from_samples(&samples, 1, 16, rate);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size).unwrap();
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).unwrap();
    let mut data = sink.as_slice().to_vec();
    // A fixed-block stream has equal minimum and maximum sizes, even with a short final block.
    data.copy_within(10..12, 8);
    data
}
