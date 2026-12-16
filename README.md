<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/logo-dark.svg">
    <img src="./assets/logo-light.svg" alt="tsig" width="420">
  </picture>
</h1>

<p align="center">
Hear a song, read its time signature.
</p>

<p align="center">
  <a href="https://github.com/MGross21/tsig/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/MGross21/tsig/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://ratatui.rs"><img alt="Built with Ratatui" src="https://ratatui.rs/built-with-ratatui/badge.svg"></a>
</p>

<p align="center">
  <img src="./assets/demo.gif" alt="Unsquare Dance scrolling past the playhead while tsig settles on 7/4" width="100%">
</p>

tsig plays a song and works out its meter as it listens, along with the tempo and key. Every estimate uses only the audio heard so far, so what you see is what a listener could know at that moment.

## Install

Grab a binary from [Releases](https://github.com/MGross21/tsig/releases), or build it:

```bash
cargo install --git https://github.com/MGross21/tsig
```

Linux needs ALSA headers (`libasound2-dev`, `alsa-lib-devel`, or `nix develop`).

## Use

```bash
tsig                  # launch, then drop a file onto the terminal, type a path, press tab to browse, or ctrl-l to listen
tsig song.mp3         # open a file straight away
tsig --listen         # follow the default input device live
tsig devices          # list input devices; pick one with --device <id or part of its name>
tsig analyze *.mp3    # print the meter, tempo and key of each file
```

Reads MP3, WAV, FLAC, OGG, M4A/AAC and AIFF.

## Keys

| Key | Action |   | Key | Action |
| --- | --- | --- | --- | --- |
| `space` | Play / pause |   | `+` `-` | Zoom the waveform |
| `←` `→` | Seek 5 s |   | `o` | Open another file |
| `0` | Back to start |   | `q` | Quit |
| `r` | Reset (live) |   |  |  |

## How it works

Spectral flux → tempo → dynamic-programming beat tracking → metrical templates and beat-similarity repetition, scored against 4/4, 3/4, 6/8, 12/8, 5/4 and 7/4. The models, sources and results are in [RESEARCH.md](./docs/RESEARCH.md).
