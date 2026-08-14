use std::collections::VecDeque;
use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::sync::mpsc::{self, SyncSender};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use tuner::pitch::{detect_pitch, frequency_to_note};

const FRAME_SIZE: usize = 4096;
const HOP_SIZE: usize = 2048;
const YIN_THRESHOLD: f32 = 0.15;

#[derive(Debug)]
struct Options {
    device: Option<String>,
    concert_a: f32,
    min_frequency: f32,
    max_frequency: f32,
    list_devices: bool,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let options = parse_options()?;
    let host = cpal::default_host();

    if options.list_devices {
        println!("Available input devices:");
        for device in host.input_devices()? {
            println!("  {device}");
        }
        return Ok(());
    }

    let device = match &options.device {
        Some(query) => host
            .input_devices()?
            .find(|device| {
                device
                    .to_string()
                    .to_lowercase()
                    .contains(&query.to_lowercase())
            })
            .ok_or_else(|| format!("no input device contains {query:?}; try --list-devices"))?,
        None => host
            .default_input_device()
            .ok_or("no default microphone found; try --list-devices")?,
    };
    let supported = device.default_input_config()?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate as f32;
    let channels = config.channels as usize;

    let (sender, receiver) = mpsc::sync_channel::<Vec<f32>>(8);
    let stream = build_stream(&device, &config, sample_format, channels, sender)?;

    eprintln!(
        "Listening on {device} ({} Hz, {} channel{}). Press Ctrl-C to quit.",
        sample_rate as u32,
        channels,
        if channels == 1 { "" } else { "s" }
    );
    stream.play()?;

    let mut samples = VecDeque::with_capacity(FRAME_SIZE * 2);
    while let Ok(chunk) = receiver.recv() {
        samples.extend(chunk);
        while samples.len() >= FRAME_SIZE {
            let frame: Vec<f32> = samples.iter().take(FRAME_SIZE).copied().collect();
            display_pitch(&frame, sample_rate, &options)?;
            samples.drain(..HOP_SIZE);
        }
    }

    Ok(())
}

fn display_pitch(frame: &[f32], sample_rate: f32, options: &Options) -> io::Result<()> {
    let output = detect_pitch(
        frame,
        sample_rate,
        options.min_frequency,
        options.max_frequency,
        YIN_THRESHOLD,
    )
    .and_then(|pitch| {
        frequency_to_note(pitch.frequency, options.concert_a).map(|note| (pitch, note))
    })
    .map(|(pitch, note)| {
        let direction = if note.cents.abs() < 3.0 {
            "in tune"
        } else if note.cents < 0.0 {
            "flat   "
        } else {
            "sharp  "
        };
        let meter = tuning_meter(note.cents);
        format!(
            "{:>2}{}  {:>7.2} Hz  {:+6.1} cents  {}  {}  confidence {:>3.0}%",
            note.name,
            note.octave,
            pitch.frequency,
            note.cents,
            meter,
            direction,
            pitch.clarity * 100.0,
        )
    })
    .unwrap_or_else(|| "Play a single note…".to_owned());

    print!("\r\x1b[2K{output}");
    io::stdout().flush()
}

fn tuning_meter(cents: f32) -> String {
    let in_tune = cents.abs() < 3.0;
    let position = if in_tune {
        10
    } else {
        (((cents.clamp(-50.0, 50.0) + 50.0) / 5.0).round() as usize).min(20)
    };
    let mut meter = ['-'; 21];
    meter[10] = '|';
    meter[position] = if in_tune { '*' } else { '^' };
    format!("[{}]", meter.iter().collect::<String>())
}

trait ToF32 {
    fn to_f32(self) -> f32;
}

impl ToF32 for f32 {
    fn to_f32(self) -> f32 {
        self
    }
}
impl ToF32 for f64 {
    fn to_f32(self) -> f32 {
        self as f32
    }
}
impl ToF32 for i16 {
    fn to_f32(self) -> f32 {
        self as f32 / i16::MAX as f32
    }
}
impl ToF32 for i32 {
    fn to_f32(self) -> f32 {
        self as f32 / i32::MAX as f32
    }
}
impl ToF32 for u16 {
    fn to_f32(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}
impl ToF32 for u32 {
    fn to_f32(self) -> f32 {
        (self as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
    }
}

fn build_stream(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    sender: SyncSender<Vec<f32>>,
) -> Result<Stream, Box<dyn Error>> {
    macro_rules! stream {
        ($sample:ty) => {{
            let sender = sender.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[$sample], _| send_mono(data, channels, &sender),
                |error| eprintln!("\nmicrophone stream error: {error}"),
                None,
            )?
        }};
    }

    let stream = match format {
        SampleFormat::F32 => stream!(f32),
        SampleFormat::F64 => stream!(f64),
        SampleFormat::I16 => stream!(i16),
        SampleFormat::I32 => stream!(i32),
        SampleFormat::U16 => stream!(u16),
        SampleFormat::U32 => stream!(u32),
        other => return Err(format!("unsupported microphone sample format: {other}").into()),
    };
    Ok(stream)
}

fn send_mono<T: ToF32 + Copy>(data: &[T], channels: usize, sender: &SyncSender<Vec<f32>>) {
    let mono = data
        .chunks_exact(channels)
        .map(|frame| frame.iter().map(|sample| sample.to_f32()).sum::<f32>() / channels as f32)
        .collect();
    // Never block the real-time audio callback. Dropping an occasional full
    // buffer is better than causing an input underrun.
    let _ = sender.try_send(mono);
}

fn parse_options() -> Result<Options, Box<dyn Error>> {
    parse_options_from(env::args().skip(1))
}

fn parse_options_from(
    arguments: impl IntoIterator<Item = String>,
) -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        device: None,
        concert_a: 440.0,
        min_frequency: 70.0,
        max_frequency: 1_400.0,
        list_devices: false,
    };
    let mut args = arguments.into_iter();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            "--list-devices" => options.list_devices = true,
            "--device" => options.device = Some(args.next().ok_or("--device needs a name")?),
            "--a4" => options.concert_a = parse_positive(args.next(), "--a4")?,
            "--min-frequency" => {
                options.min_frequency = parse_positive(args.next(), "--min-frequency")?
            }
            "--max-frequency" => {
                options.max_frequency = parse_positive(args.next(), "--max-frequency")?
            }
            other => return Err(format!("unknown argument {other:?}; try --help").into()),
        }
    }
    if options.min_frequency >= options.max_frequency {
        return Err("--min-frequency must be lower than --max-frequency".into());
    }
    Ok(options)
}

fn parse_positive(value: Option<String>, flag: &str) -> Result<f32, Box<dyn Error>> {
    let parsed: f32 = value
        .ok_or_else(|| format!("{flag} needs a number"))?
        .parse()?;
    if parsed <= 0.0 {
        return Err(format!("{flag} must be positive").into());
    }
    Ok(parsed)
}

fn print_help() {
    println!(
        "tuner - a real-time chromatic guitar tuner\n\n\
         Usage: tuner [OPTIONS]\n\n\
         Options:\n  \
           --list-devices          List microphones and exit\n  \
           --device <NAME>         Use the first microphone containing NAME\n  \
           --a4 <HZ>               Concert-A reference [default: 440]\n  \
           --min-frequency <HZ>    Lowest detected pitch [default: 70]\n  \
           --max-frequency <HZ>    Highest detected pitch [default: 1400]\n  \
         -h, --help                Show this help"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(arguments: &[&str]) -> Result<Options, Box<dyn Error>> {
        parse_options_from(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn parses_defaults() {
        let parsed = options(&[]).unwrap();
        assert!(parsed.device.is_none());
        assert_eq!(parsed.concert_a, 440.0);
        assert_eq!(parsed.min_frequency, 70.0);
        assert_eq!(parsed.max_frequency, 1_400.0);
        assert!(!parsed.list_devices);
    }

    #[test]
    fn parses_all_runtime_options() {
        let parsed = options(&[
            "--device",
            "USB Audio",
            "--a4",
            "442",
            "--min-frequency",
            "60",
            "--max-frequency",
            "2000",
            "--list-devices",
        ])
        .unwrap();
        assert_eq!(parsed.device.as_deref(), Some("USB Audio"));
        assert_eq!(parsed.concert_a, 442.0);
        assert_eq!(parsed.min_frequency, 60.0);
        assert_eq!(parsed.max_frequency, 2_000.0);
        assert!(parsed.list_devices);
    }

    #[test]
    fn rejects_invalid_runtime_options() {
        for arguments in [
            vec!["--unknown"],
            vec!["--device"],
            vec!["--a4", "zero"],
            vec!["--a4", "-1"],
            vec!["--min-frequency", "100", "--max-frequency", "90"],
        ] {
            assert!(options(&arguments).is_err(), "accepted {arguments:?}");
        }
    }

    #[test]
    fn tuning_meter_marks_flat_center_and_sharp() {
        assert_eq!(tuning_meter(-50.0), "[^---------|----------]");
        assert_eq!(tuning_meter(0.0), "[----------*----------]");
        assert_eq!(tuning_meter(50.0), "[----------|---------^]");
        assert_eq!(tuning_meter(2.9), "[----------*----------]");
    }

    #[test]
    fn converts_supported_sample_types_to_normalized_f32() {
        assert_eq!(0.5_f32.to_f32(), 0.5);
        assert!((i16::MIN.to_f32() + 1.0).abs() < 0.0001);
        assert_eq!(0_u16.to_f32(), -1.0);
        assert!(u16::MAX.to_f32() > 0.999);
        assert!((u32::MAX.to_f32() - 1.0).abs() < f32::EPSILON);
    }
}
