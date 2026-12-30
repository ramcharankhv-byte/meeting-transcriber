//! Turns the sources that are switched on into text. One thread, one model.

use crate::capture::{Capture, Levels, Source, RATE};
use crate::moonshine::{Line, Model, Stream};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const UPDATE_EVERY: Duration = Duration::from_secs(1);

pub enum Command {
    /// Turns a source on or off while running.
    Switch(Source, bool),
    /// Ends the transcript and begins a new one at time zero, without a gap in the recording.
    Fresh,
    Stop,
}

pub enum Event {
    /// `start` is seconds since the engine started. Text that is not final will change.
    Text { source: Source, start: f64, text: String, is_final: bool },
    /// The old transcript is complete. Everything after this belongs to a new one.
    Fresh,
    /// Recording stopped working, or None when it works again.
    Problem { source: Source, message: Option<String> },
    /// Total seconds of audio thrown away because the computer was too slow.
    Lost { source: Source, seconds: f64 },
}

struct Active<'m> {
    capture: Capture,
    stream: Stream<'m>,
    /// When this source was switched on, in seconds since the recording began.
    offset: f64,
    last_pass: Instant,
    problem: Option<String>,
    lost: f64,
}

impl<'m> Active<'m> {
    // began: when the recording began. Returns the source with its own, empty transcript.
    fn new(model: &'m Model, capture: Capture, began: Instant) -> Result<Self, String> {
        Ok(Self {
            stream: model.stream()?,
            offset: capture.started.saturating_duration_since(began).as_secs_f64(),
            capture,
            last_pass: Instant::now(),
            problem: None,
            lost: 0.0,
        })
    }
}

/// began: time zero of the transcript. running: sources already recording, for example since
/// before the model was loaded; their buffered audio is transcribed first.
/// Runs until told to stop. Calls `on_event` for everything the user should see, and keeps
/// `levels` up to date for a sound meter.
/// Returns Err only when the model itself fails.
pub fn run(
    model: &Model,
    mut began: Instant,
    running: Vec<Capture>,
    commands: &Receiver<Command>,
    levels: &Arc<Levels>,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), String> {
    let mut active = running
        .into_iter()
        .map(|capture| Active::new(model, capture, began))
        .collect::<Result<Vec<_>, _>>()?;
    let mut audio = Vec::new();
    loop {
        match commands.try_recv() {
            Ok(Command::Switch(source, on)) => {
                let running = active.iter().position(|a| a.capture.source == source);
                match (running, on) {
                    (None, true) => {
                        let capture = Capture::start(source, levels.clone());
                        active.push(Active::new(model, capture, began)?);
                    }
                    (Some(index), false) => stop(active.remove(index), &mut audio, on_event)?,
                    _ => {}
                }
                continue;
            }
            Ok(Command::Fresh) => {
                for a in &mut active {
                    let old = std::mem::replace(&mut a.stream, model.stream()?);
                    finish(a.offset, &mut a.capture, old, &mut audio, on_event)?;
                    a.offset = 0.0;
                }
                began = Instant::now();
                on_event(Event::Fresh);
                continue;
            }
            Ok(Command::Stop) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {}
        }

        for a in &mut active {
            audio.clear();
            a.capture.read(&mut audio);
            if !audio.is_empty() {
                a.stream.add_audio(&audio, RATE)?;
            }
            let problem = a.capture.problem();
            if problem != a.problem {
                a.problem = problem.clone();
                on_event(Event::Problem { source: a.capture.source, message: problem });
            }
            let lost = a.capture.lost_seconds();
            if lost > a.lost {
                a.lost = lost;
                on_event(Event::Lost { source: a.capture.source, seconds: lost });
            }
        }

        // The source that has waited longest goes first.
        match active.iter_mut().min_by_key(|a| a.last_pass) {
            Some(a) if a.last_pass.elapsed() >= UPDATE_EVERY => {
                a.last_pass = Instant::now();
                let lines = a.stream.transcribe()?;
                report(a.capture.source, a.offset, lines, on_event);
            }
            _ => thread::sleep(Duration::from_millis(20)),
        }
    }
    for a in active {
        stop(a, &mut audio, on_event)?;
    }
    Ok(())
}

// Stops one source and reports everything it still had to say.
fn stop(
    mut a: Active,
    audio: &mut Vec<f32>,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), String> {
    a.capture.stop();
    finish(a.offset, &mut a.capture, a.stream, audio, on_event)
}

// Gives a stream the audio recorded so far, ends it, and reports its last lines.
fn finish(
    offset: f64,
    capture: &mut Capture,
    mut stream: Stream,
    audio: &mut Vec<f32>,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), String> {
    audio.clear();
    capture.read(audio);
    if !audio.is_empty() {
        stream.add_audio(audio, RATE)?;
    }
    report(capture.source, offset, stream.finish()?, on_event);
    Ok(())
}

// offset: when the source was switched on. Sends each line that has words.
fn report(source: Source, offset: f64, lines: Vec<Line>, on_event: &mut dyn FnMut(Event)) {
    for line in lines.into_iter().filter(|l| !l.text.is_empty()) {
        on_event(Event::Text {
            source,
            start: offset + line.start as f64,
            text: line.text,
            is_final: line.is_final,
        });
    }
}
