# ADR 0005 — Browser equalization and shared PCM processing

Accepted on 2026-12-29.

## Context

Listeners want to adjust the sound during playback without requesting the media again.
Native applications and browsers can share the same filters when they process decoded PCM samples.
The browser decodes original files, converted streams and videos through media elements.

## Decision

The dependency-free `hibari-eq` crate owns the ten bands, eleven built-in presets and signal processing.
The public `Equalizer` takes the output sample rate and processes planar floating-point PCM in place.
Its `Settings` contain the enabled flag and ten gains in half-decibel steps within ±12 dB.
The crate rejects invalid gains and channel layouts before changing the output.
Each listener owns an instance and can reset its filter history independently of its settings.
Applications can pin the crate to a Git revision and apply the filters after decoding audio.

The center frequencies in hertz are 31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000 and 16000.
The processor skips frequencies at or above half the output sample rate.
It uses cascaded peaking filters with one-octave bandwidth from the [Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/).
Near the Nyquist limit it caps the bandwidth correction to keep the coefficients finite.
It estimates the maximum combined boost at 48 points per octave and applies the corresponding attenuation before filtering.
A linked peak limiter protects all channels together and releases over 100 ms.
The Rust constructor enables both protections by default.
The WebAssembly adapter explicitly disables both to preserve the requested boost.
The browser volume control allows the listener to reduce output that would otherwise clip.
Changes crossfade over 20 ms and rapid edits retain the latest requested curve.
Flat and disabled settings pass samples through unchanged after the transition.

The WebAssembly adapter exposes the same presets and band definitions to the UI.
The player creates one audio context on a user gesture and connects its media sources to a single AudioWorklet for the lifetime of the player.
The worklet uses a fixed PCM buffer and processes longer blocks in chunks.
Switching EQ on or off keeps the same connection and queue.
Seeking and abrupt track changes clear the filter history.
An overlap preserves the filter history across both songs.
DLNA and playlist clients receive the existing media resources.

The browser stores the last settings and named presets per origin.
The first visit starts with EQ off and a flat curve.
Invalid saved values fall back to defaults and storage failures leave the settings usable in memory.
These preferences belong to the browser and have no server-side lifecycle or line items.
Playback transitions continue to follow [ADR 0002](0002-playback-sessions.md).

If the audio context interrupts playback, the player pauses the media and resumes when the context runs again.
Manual pause, stop and track changes cancel any pending automatic resume.
If initialization fails, the player uses native playback.
If the processor fails after connection, the source connects directly to the audio destination.
The UI reports that EQ is unavailable.

## Consequences

Rust and the browser share one implementation and one preset catalog.
The executable embeds the worklet and the WebAssembly module with its verified SBOM.
The UI permits WebAssembly compilation through `wasm-unsafe-eval` and loads scripts from its own origin.
An interrupted audio context can require a fresh user gesture on mobile devices.
