//! Terminal app: live text from the computer's sound and the microphone.

use meeting_transcriber::capture::{Capture, Levels, Source, RATE};
use meeting_transcriber::engine::{self, Command, Event};
use meeting_transcriber::moonshine::{Model, Size};
use meeting_transcriber::stats::{cpu_seconds, peak_ram_mb};
use meeting_transcriber::transcript::{format_line, Transcript};
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: meeting-transcriber [--mic] [--no-sound] [--small] [--levels] [--for SECONDS]";

struct Args {
    sound: bool,
    mic: bool,
    size: Size,
    levels: bool,
    seconds: Option<u64>,
}

// Reads the command line. Returns the settings, or a message saying what is wrong.
fn parse_args() -> Result<Args, String> {
    let mut a = Args { sound: true, mic: false, size: Size::Medium, levels: false, seconds: None };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--mic" => a.mic = true,
            "--no-sound" => a.sound = false,
            "--small" => a.size = Size::Small,
            "--levels" => a.levels = true,
            "--for" => a.seconds = Some(words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(a)
}

// Shows how loud each source is, without transcribing or saving anything.
fn show_levels(args: &Args) {
    let levels = Arc::new(Levels::default());
    let mut captures = vec![];
    for (on, source) in [(args.sound, Source::Sound), (args.mic, Source::Mic)] {
        if on {
            captures.push((source, Capture::start(source, levels.clone()), 0usize));
        }
    }
    let started = Instant::now();
    let limit = Duration::from_secs(args.seconds.unwrap_or(10));
    while started.elapsed() < limit {
        thread::sleep(Duration::from_millis(500));
        for (source, capture, total) in &mut captures {
            let mut audio = vec![];
            capture.read(&mut audio);
            *total += audio.len();
            let peak = levels.take(*source);
            println!(
                "{source:<5?} {:<30} {peak:.3}   recorded {:.2} s, clock {:.2} s   {}",
                "#".repeat((peak.sqrt() * 30.0) as usize),
                *total as f64 / RATE as f64,
                started.elapsed().as_secs_f64(),
                capture.problem().unwrap_or_default(),
            );
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    if args.levels {
        show_levels(&args);
        return Ok(());
    }

    println!("Loading the model...");
    let model = Model::load(args.size.folder(), args.size, &[])?;
    let mut transcript = Transcript::create(Path::new("transcripts")).map_err(|e| e.to_string())?;

    let (send, commands) = mpsc::channel();
    let (mut sound, mut mic) = (args.sound, args.mic);
    let _ = send.send(Command::Switch(Source::Sound, sound));
    let _ = send.send(Command::Switch(Source::Mic, mic));
    if let Some(seconds) = args.seconds {
        let send = send.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(seconds));
            let _ = send.send(Command::Stop);
        });
    }
    let from_keyboard = send.clone();
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            let command = match line.trim() {
                "s" => {
                    sound = !sound;
                    Command::Switch(Source::Sound, sound)
                }
                "m" => {
                    mic = !mic;
                    Command::Switch(Source::Mic, mic)
                }
                "q" => Command::Stop,
                _ => continue,
            };
            println!("[sound {}, mic {}]", on_off(sound), on_off(mic));
            let _ = from_keyboard.send(command);
        }
    });

    println!("RECORDING  sound {}, mic {}", on_off(sound), on_off(mic));
    println!("Tell everyone in the meeting, and use earphones if the mic is on.");
    println!("Type s, m or q and press Enter: switch sound, switch mic, quit.\n");

    let live = io::stdout().is_terminal();
    let (started, cpu_before) = (Instant::now(), cpu_seconds());
    let mut save_error = None;
    engine::run(&model, started, vec![], &commands, &Arc::default(), &mut |event| match event {
        Event::Text { source, start, text, is_final } => {
            let line = format_line(source, start, &text);
            if is_final {
                println!("{}{line}", if live { "\r\x1b[K" } else { "" });
                if let Err(error) = transcript.add(source, start, &text) {
                    save_error.get_or_insert(error);
                }
            } else if live {
                // Text still being spoken: one line that keeps being replaced.
                let short: String = line.chars().take(100).collect();
                print!("\r\x1b[K\x1b[2m{short}\x1b[0m");
                let _ = io::stdout().flush();
            }
        }
        Event::Fresh => {} // This app has no command for it.
        Event::Problem { source, message: Some(message) } => {
            println!("! {source:?} is not being recorded: {message}");
        }
        Event::Problem { source, message: None } => println!("{source:?} works again."),
        Event::Lost { source, seconds } => {
            println!("! {source:?}: {seconds:.1} s of audio lost, the computer is too slow");
        }
    })?;

    let cores = thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let cpu = 100.0 * (cpu_seconds() - cpu_before) / started.elapsed().as_secs_f64() / cores;
    println!("\nStopped. CPU {cpu:.1}%, peak RAM {:.0} MB", peak_ram_mb());
    match save_error {
        Some(error) => Err(format!("some lines were not saved to {}: {error}", transcript.path.display())),
        None => {
            println!("Saved to {}", transcript.path.display());
            Ok(())
        }
    }
}

// Returns the word shown for a switch.
fn on_off(on: bool) -> &'static str {
    if on { "ON" } else { "off" }
}

fn main() {
    if let Err(message) = run() {
        eprintln!("error: {message}");
        std::process::exit(1);
    }
}
