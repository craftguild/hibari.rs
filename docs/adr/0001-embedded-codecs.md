# ADR 0001 — Embedded audio codecs and original video

Accepted on 2026-12-28.

## Context

A home server must deliver FLAC over a mobile connection and extract audio from video. Installing media tools on each host complicates deployment.

## Decision

Use Symphonia to read containers, tags and supported audio. Compile LAME and libopus into the executable. Encode MP3 at 192 kbps by default and offer Opus at 128 kbps or original audio through configuration. Serve video in its original format.

## Consequences

Audio conversion starts as the server reads the file. Video playback depends on the target device's codecs. The application embeds codec notices and records the native components in the SBOM. Distribution requires corresponding sources and rebuilding instructions.
