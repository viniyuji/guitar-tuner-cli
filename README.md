# Guitar Tuner CLI

A small real-time chromatic guitar tuner for the terminal, written in Rust. It
captures the default microphone with [CPAL](https://crates.io/crates/cpal), uses
the YIN algorithm to estimate the frequency, then maps that pitch to
the nearest equal-tempered note and its tuning error in cents.

## Run it

```sh
cargo run --release
```

Play one note at a time and let it ring. The center of the meter is in tune;
negative cents are flat and positive cents are sharp. The detected note is shown
in large block text and remains on screen during silence, until another note is
detected. Use `Ctrl-C` to quit.

```text
██████████  ██████
██          ██    ██
██                ██
████████      ████
██          ██
██          ██
██████████  ██████████
  82.31 Hz    -2.1 cents  confidence  98%
[----------*----------]  in tune
```

On Linux, compiling CPAL may require the ALSA development package:

```sh
# Debian/Ubuntu
sudo apt install libasound2-dev pkg-config

# Fedora
sudo dnf install alsa-lib-devel
```

macOS may ask for microphone access on first run. On Windows, no extra audio
development package should be needed.

## How it works

The tuner downmixes microphone input to mono and analyzes overlapping 4096-sample
windows. YIN looks for repetition in the waveform, which corresponds to its
period and therefore its frequency. This is generally more reliable for a
single guitar note than choosing the largest FFT bin because guitar notes have
strong harmonics that can be louder than the fundamental.

Notes are displayed with canonical sharp names (`F`, for example, rather than
the enharmonic spelling `E#`). The default 70–1400 Hz range covers a standard
guitar and helps reject unrelated low- and high-frequency noise.

## Test

```sh
cargo test
```

The tests generate synthetic pure and harmonic-rich guitar tones, so the pitch
detector can be checked without a microphone. If the platform audio headers are
not installed yet, the signal-processing tests can still run with:

```sh
cargo test --no-default-features
```
