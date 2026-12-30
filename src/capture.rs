//! Records the computer's sound or the microphone on its own thread.
//!
//! The thread only copies audio into a ring buffer, so a slow model can never make it miss
//! sound. It also keeps the audio in step with the clock: when Windows sends nothing, which it
//! may do during silence, the gap is filled with zeros. Sample number / RATE is therefore
//! always the time since the recording started.

use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WasapiError, WaveFormat};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Samples per second. Windows converts to this for us; it is what the model works with.
pub const RATE: u32 = 16_000;

const BUFFER_SECONDS: usize = 10;
/// Clock differences smaller than this are normal jitter, not a gap.
const JITTER: u64 = RATE as u64 / 20;
/// How late a packet may arrive before we decide there was silence.
const LATE: u64 = RATE as u64 * 3 / 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Everything the computer plays, from every app.
    Sound,
    Mic,
}

/// How loud each source is. Capture threads write it, a sound meter reads it.
#[derive(Default)]
pub struct Levels {
    sound: AtomicU32,
    mic: AtomicU32,
}

impl Levels {
    /// Returns the loudest sample since the last call, from 0 to 1. Silence and "off" are both 0.
    pub fn take(&self, source: Source) -> f32 {
        f32::from_bits(self.of(source).swap(0, Ordering::Relaxed))
    }

    // Remembers these samples' loudest value until the next `take`.
    fn hear(&self, source: Source, samples: &[f32]) {
        let peak = samples.iter().fold(0f32, |max, s| max.max(s.abs())).min(1.0);
        // The bits of positive floats sort in the same order as the numbers themselves.
        self.of(source).fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    // Returns where a source's level is stored.
    fn of(&self, source: Source) -> &AtomicU32 {
        match source {
            Source::Sound => &self.sound,
            Source::Mic => &self.mic,
        }
    }
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    lost: AtomicU64,
    problem: Mutex<Option<String>>,
}

/// A running recording. Dropping it stops the recording.
pub struct Capture {
    pub source: Source,
    pub started: Instant,
    samples: Consumer<f32>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Starts recording and reports loudness to `levels`. Failures, such as no microphone, show up
    /// later in `problem`.
    pub fn start(source: Source, levels: Arc<Levels>) -> Self {
        let (writer, samples) = RingBuffer::new(RATE as usize * BUFFER_SECONDS);
        let shared = Arc::new(Shared::default());
        let for_thread = shared.clone();
        let started = Instant::now();
        let thread = thread::spawn(move || {
            let mut timeline = Timeline { writer, started: clock(), written: 0, lost: 0 };
            while !for_thread.stop.load(Ordering::Relaxed) {
                if let Err(error) = record(source, &mut timeline, &for_thread, &levels) {
                    *for_thread.problem.lock().unwrap() = Some(error.to_string());
                    // For example, the device was unplugged. Try again soon.
                    thread::sleep(Duration::from_secs(1));
                    timeline.fill_until(timeline.position(clock()));
                }
            }
        });
        Self { source, started, samples, shared, thread: Some(thread) }
    }

    /// Adds all audio recorded since the last call to the end of `into`.
    pub fn read(&mut self, into: &mut Vec<f32>) {
        let old = into.len();
        into.resize(old + self.samples.slots(), 0.0);
        let _ = self.samples.pop_partial_slice(&mut into[old..]);
    }

    /// Returns why recording is not working right now, or None when all is well.
    pub fn problem(&self) -> Option<String> {
        self.shared.problem.lock().unwrap().clone()
    }

    /// Returns how many seconds of audio were thrown away because the reader was too slow.
    pub fn lost_seconds(&self) -> f64 {
        self.shared.lost.load(Ordering::Relaxed) as f64 / RATE as f64
    }

    /// Stops recording. Audio already recorded can still be read.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

// Records until asked to stop (Ok), or until Windows reports a problem (Err).
fn record(
    source: Source,
    timeline: &mut Timeline,
    shared: &Shared,
    levels: &Levels,
) -> Result<(), WasapiError> {
    windows_core::init_mta()?;
    let mut client = match source {
        // "All apps except our own", which works whichever output device each app uses.
        Source::Sound => {
            AudioClient::new_application_loopback_client(std::process::id(), false).join()?
        }
        // Moves by itself when the user plugs in another microphone.
        Source::Mic => AudioClient::new_default_device_client(Direction::Capture).join()?,
    };
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 1, None);
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 2_000_000 };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let ready = client.set_get_eventhandle()?;
    let packets = client.get_audiocaptureclient()?;
    client.start_stream()?;
    *shared.problem.lock().unwrap() = None;

    let mut bytes = VecDeque::new();
    let mut samples = Vec::new();
    while !shared.stop.load(Ordering::Relaxed) {
        // A timeout is not an error: Windows may stay quiet while nothing plays.
        let _ = ready.wait_for_event(100);
        while packets.get_next_packet_size()?.unwrap_or(0) > 0 {
            bytes.clear();
            let info = packets.read_from_device_to_deque(&mut bytes)?;
            samples.clear();
            samples.extend(
                bytes
                    .make_contiguous()
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            );
            let time = (!info.flags.timestamp_error && info.timestamp > 0).then_some(info.timestamp);
            timeline.add(time, &samples);
            levels.hear(source, &samples);
        }
        timeline.fill_until(timeline.position(clock()).saturating_sub(LATE));
        shared.lost.store(timeline.lost, Ordering::Relaxed);
    }
    client.stop_stream()
}

// Returns the Windows clock in units of 100 ns, the same clock WASAPI stamps packets with.
fn clock() -> u64 {
    let (mut ticks, mut per_second) = (0i64, 0i64);
    // SAFETY: both pointers are valid. These calls cannot fail on Windows XP or later.
    unsafe {
        QueryPerformanceFrequency(&mut per_second);
        QueryPerformanceCounter(&mut ticks);
    }
    (ticks as u128 * 10_000_000 / per_second as u128) as u64
}

/// Writes audio to the ring buffer at the position its clock time says it belongs.
struct Timeline {
    writer: Producer<f32>,
    started: u64,
    /// Samples written so far, which is also the position of the next one.
    written: u64,
    lost: u64,
}

impl Timeline {
    // time: a clock() value. Returns the sample position it belongs to, 0 if before the start.
    fn position(&self, time: u64) -> u64 {
        time.saturating_sub(self.started) * RATE as u64 / 10_000_000
    }

    // time: when the first sample was played, or None if unknown. Fills any gap, then writes.
    fn add(&mut self, time: Option<u64>, samples: &[f32]) {
        if let Some(time) = time {
            let position = self.position(time);
            if position > self.written + JITTER {
                self.fill_until(position);
            }
        }
        let (_, left) = self.writer.push_partial_slice(samples);
        self.written += (samples.len() - left.len()) as u64;
        // Not counted in `written`, so the next packet leaves a silent gap here and everything
        // after it keeps the right time.
        self.lost += left.len() as u64;
    }

    // Writes silence up to a sample position, as far as there is room.
    fn fill_until(&mut self, position: u64) {
        let missing = position.saturating_sub(self.written) as usize;
        let count = missing.min(self.writer.slots());
        for _ in 0..count {
            let _ = self.writer.push(0.0);
        }
        self.written += count as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 10_000_000;

    fn timeline(capacity: usize) -> (Timeline, Consumer<f32>) {
        let (writer, reader) = RingBuffer::new(capacity);
        (Timeline { writer, started: 5 * SECOND, written: 0, lost: 0 }, reader)
    }

    #[test]
    fn a_pause_becomes_silence_so_later_audio_keeps_its_time() {
        let (mut t, mut reader) = timeline(RATE as usize * 5);
        t.add(Some(5 * SECOND), &[1.0; 100]);
        t.add(Some(7 * SECOND), &[1.0; 100]);
        let mut all = vec![0.0; reader.slots()];
        reader.pop_entire_slice(&mut all).unwrap();
        assert_eq!(all.len(), 2 * RATE as usize + 100);
        assert_eq!(all[100], 0.0);
        assert_eq!(all[2 * RATE as usize], 1.0);
    }

    #[test]
    fn small_clock_jitter_adds_nothing() {
        let (mut t, reader) = timeline(RATE as usize);
        t.add(Some(5 * SECOND), &[1.0; 160]);
        t.add(Some(5 * SECOND + SECOND / 50), &[1.0; 160]);
        assert_eq!(reader.slots(), 320);
    }

    #[test]
    fn audio_that_does_not_fit_is_counted_and_later_audio_keeps_its_time() {
        let (mut t, mut reader) = timeline(1000);
        t.add(Some(5 * SECOND), &[1.0; 1500]);
        assert_eq!(t.lost, 500);
        reader.pop_entire_slice(&mut [0.0; 1000]).unwrap();
        t.add(Some(5 * SECOND + SECOND / 8), &[1.0; 10]); // position 2000
        assert_eq!(t.written, 2010);
    }
}
