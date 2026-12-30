//! Benchmark: turns WAV files into timestamped text and measures what it costs.
//! Two files play at the same time, like the two sides of a meeting.

use meeting_transcriber::moonshine::{self, Line, Model, Size, Stream};
use meeting_transcriber::stats::{cpu_seconds, peak_ram_mb};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessAffinityMask};

const USAGE: &str = "usage: bench [--model small|medium] [--interval SECONDS] \
[--from SECONDS] [--seconds SECONDS] [--cores N] [--one-thread] [--set NAME=VALUE] [--fast] [--out FILE] A.wav [B.wav]";

struct Args {
    size: Size,
    interval: f64,
    from: f64,
    seconds: f64,
    cores: Option<u32>,
    one_thread: bool,
    settings: Vec<(String, String)>,
    fast: bool,
    out: Option<PathBuf>,
    wavs: Vec<PathBuf>,
}

// Reads the command line. Returns the settings, or a message saying what is wrong.
fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        size: Size::Medium,
        interval: 1.0,
        from: 0.0,
        seconds: 60.0,
        cores: None,
        one_thread: false,
        settings: vec![],
        fast: false,
        out: None,
        wavs: vec![],
    };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} needs a value"));
        match word.as_str() {
            "--model" => {
                a.size = match value()?.as_str() {
                    "small" => Size::Small,
                    "medium" => Size::Medium,
                    other => return Err(format!("unknown model: {other}")),
                }
            }
            "--interval" => a.interval = number(&value()?)?,
            "--from" => a.from = number(&value()?)?,
            "--seconds" => a.seconds = number(&value()?)?,
            "--out" => a.out = Some(value()?.into()),
            "--cores" => a.cores = Some(value()?.parse().map_err(|_| "bad number of cores")?),
            "--one-thread" => a.one_thread = true,
            "--set" => {
                let text = value()?;
                let (name, value) = text.split_once('=').ok_or("--set needs NAME=VALUE")?;
                a.settings.push((name.into(), value.into()));
            }
            "--fast" => a.fast = true,
            flag if flag.starts_with("--") => return Err(format!("unknown option: {flag}")),
            path => a.wavs.push(path.into()),
        }
    }
    if a.wavs.is_empty() || a.wavs.len() > 2 || a.interval <= 0.0 {
        return Err(USAGE.into());
    }
    Ok(a)
}

// text: a number of seconds. Returns it, or an error when it is negative or not a number.
fn number(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() && n >= 0.0 => Ok(n),
        _ => Err(format!("not a valid number of seconds: {text}")),
    }
}

// count: how many CPU cores this program may use. Fails if the computer has fewer.
fn limit_cores(count: u32) -> Result<(), String> {
    let mask = 1usize.checked_shl(count).unwrap_or(0).wrapping_sub(1);
    // SAFETY: only changes a setting of our own process.
    if count == 0 || unsafe { SetProcessAffinityMask(GetCurrentProcess(), mask) } == 0 {
        return Err(format!("cannot limit to {count} cores"));
    }
    Ok(())
}

// Reads part of a mono 16-bit WAV. Returns the samples between -1 and 1, and the sample rate.
fn read_wav(path: &Path, from: f64, seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let mut wav = hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = wav.spec();
    if spec.channels != 1 || spec.bits_per_sample != 16 {
        return Err(format!("{}: need a mono 16-bit WAV", path.display()));
    }
    let rate = spec.sample_rate as f64;
    wav.seek((from * rate) as u32).map_err(|e| e.to_string())?;
    let samples: Result<Vec<f32>, _> = wav
        .samples::<i16>()
        .take((seconds * rate) as usize)
        .map(|s| s.map(|s| s as f32 / 32768.0))
        .collect();
    Ok((samples.map_err(|e| e.to_string())?, spec.sample_rate))
}

// values: any measurements; p: 0.5 for the middle, 0.95 for near the worst. Returns 0 if empty.
fn percentile(values: &mut [f64], p: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => 0.0,
        n => values[((n - 1) as f64 * p).round() as usize],
    }
}

struct Source<'m> {
    label: &'static str,
    samples: Vec<f32>,
    rate: u32,
    sent: usize,
    last_pass: f64,
    stream: Stream<'m>,
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let mut out = match &args.out {
        Some(path) => Some(File::create(path).map_err(|e| e.to_string())?),
        None => None,
    };

    // Read this before limiting the cores, because the limit changes the answer.
    let all_cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    if let Some(count) = args.cores {
        limit_cores(count)?;
    }
    if args.one_thread {
        moonshine::use_single_thread();
    }

    let loading = Instant::now();
    let model = Model::load(args.size.folder(), args.size, &args.settings)?;
    let load_time = loading.elapsed().as_secs_f64();

    let mut sources = vec![];
    for (path, label) in args.wavs.iter().zip(["A", "B"]) {
        let (samples, rate) = read_wav(path, args.from, args.seconds)?;
        let stream = model.stream()?;
        sources.push(Source { label, samples, rate, sent: 0, last_pass: 0.0, stream });
    }
    let length = sources.iter().map(|s| s.samples.len() as f64 / s.rate as f64).fold(0.0, f64::max);

    let mut delays = vec![];
    let mut passes = vec![];
    // Prints and saves final lines. `now` is the playback position when the text was ready.
    let mut report = |label: &str, lines: Vec<Line>, now: f64| -> Result<(), String> {
        for line in lines.iter().filter(|l| l.is_final && !l.text.is_empty()) {
            let start = args.from + line.start as f64;
            delays.push(now - (line.start + line.duration) as f64);
            println!("[{:02}:{:04.1}] {label}: {}", start as u64 / 60, start % 60.0, line.text);
            if let Some(file) = &mut out {
                writeln!(file, "{start:.2}\t{label}\t{}", line.text).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };

    let cpu_before = cpu_seconds();
    let started = Instant::now();
    let mut fast_clock = 0.0;
    loop {
        // Playback position. In fast mode it jumps ahead instead of following the real clock.
        let now = if args.fast { fast_clock } else { started.elapsed().as_secs_f64() }.min(length);

        // Hand over the audio that would have been captured by now.
        for s in &mut sources {
            let until = ((now * s.rate as f64) as usize).min(s.samples.len());
            if until > s.sent {
                s.stream.add_audio(&s.samples[s.sent..until], s.rate)?;
                s.sent = until;
            }
        }
        if now >= length {
            break;
        }

        // The source that has waited longest goes first.
        let s = sources.iter_mut().min_by(|a, b| a.last_pass.total_cmp(&b.last_pass)).unwrap();
        if now - s.last_pass >= args.interval {
            s.last_pass = now;
            let pass = Instant::now();
            let lines = s.stream.transcribe()?;
            passes.push(pass.elapsed().as_secs_f64());
            let ready = if args.fast { now } else { started.elapsed().as_secs_f64() };
            report(s.label, lines, ready)?;
        } else if args.fast {
            fast_clock += args.interval / 2.0;
        } else {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    for s in sources {
        let lines = s.stream.finish()?;
        let ready = if args.fast { length } else { started.elapsed().as_secs_f64() };
        report(s.label, lines, ready)?;
    }

    let wall = started.elapsed().as_secs_f64();
    let cpu = cpu_seconds() - cpu_before;
    println!("\nmodel load      {load_time:.2} s");
    println!("audio / time    {length:.1} s / {wall:.1} s");
    println!("CPU             {:.1}% of the whole CPU", 100.0 * cpu / wall / all_cores);
    println!("peak RAM        {:.0} MB", peak_ram_mb());
    println!("model pass      {:.0} ms middle, {:.0} ms at 95%",
        1000.0 * percentile(&mut passes, 0.5), 1000.0 * percentile(&mut passes, 0.95));
    if !args.fast {
        println!("final text      {:.2} s middle, {:.2} s at 95%, after the phrase ends ({} lines)",
            percentile(&mut delays, 0.5), percentile(&mut delays, 0.95), delays.len());
    }
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("error: {message}");
        std::process::exit(1);
    }
}
