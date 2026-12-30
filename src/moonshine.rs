//! Safe wrapper around the Moonshine C library. All `unsafe` model code lives here.
//! The structs copy the layout in `vendor/moonshine/include/moonshine-c-api.h` (v0.1.6).

use std::cell::Cell;
use std::ffi::{c_char, CStr, CString};
use std::marker::PhantomData;
use std::path::Path;

const HEADER_VERSION: i32 = 30000;

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Size {
    Small = 4,
    Medium = 5,
}

impl Size {
    /// Returns where this model's files are, relative to the project folder.
    pub fn folder(self) -> &'static Path {
        Path::new(match self {
            Size::Small => "models/small-streaming-en",
            Size::Medium => "models/medium-streaming-en",
        })
    }
}

#[repr(C)]
struct RawOption {
    name: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct RawLine {
    text: *const c_char,
    audio_data: *const f32,
    audio_data_count: usize,
    start_time: f32,
    duration: f32,
    id: u64,
    is_complete: i8,
    is_updated: i8,
    is_new: i8,
    has_text_changed: i8,
    have_speakers_changed: i8,
    speaker_spans: *const u8,
    speaker_span_count: u64,
    last_transcription_latency_ms: u32,
    words: *const u8,
    word_count: u64,
}

#[repr(C)]
struct RawTranscript {
    lines: *const RawLine,
    line_count: u64,
}

extern "C" {
    fn moonshine_error_to_string(error: i32) -> *const c_char;
    fn moonshine_load_transcriber_from_files(
        path: *const c_char,
        model_arch: u32,
        options: *const RawOption,
        options_count: u64,
        version: i32,
    ) -> i32;
    fn moonshine_free_transcriber(model: i32);
    fn moonshine_create_stream(model: i32, flags: u32) -> i32;
    fn moonshine_free_stream(model: i32, stream: i32) -> i32;
    fn moonshine_start_stream(model: i32, stream: i32) -> i32;
    fn moonshine_stop_stream(model: i32, stream: i32) -> i32;
    fn moonshine_transcribe_add_audio_to_stream(
        model: i32,
        stream: i32,
        audio: *const f32,
        length: u64,
        sample_rate: i32,
        flags: u32,
    ) -> i32;
    fn moonshine_transcribe_stream(
        model: i32,
        stream: i32,
        flags: u32,
        out: *mut *const RawTranscript,
    ) -> i32;
}

// code: a result from the C library. Returns it if it is a success, or the library's error text.
fn check(code: i32) -> Result<i32, String> {
    if code >= 0 {
        return Ok(code);
    }
    // SAFETY: the library returns a permanent text for every code; null is handled.
    unsafe {
        let text = moonshine_error_to_string(code);
        if text.is_null() {
            return Err(format!("Moonshine error {code}"));
        }
        Err(CStr::from_ptr(text).to_string_lossy().into_owned())
    }
}

/// Makes models loaded after this call use one CPU thread instead of one per core.
pub fn use_single_thread() {
    extern "C" {
        fn _putenv_s(name: *const c_char, value: *const c_char) -> i32;
    }
    // Moonshine reads this with C's getenv, which does not see Rust's std::env::set_var on
    // Windows. The switch is undocumented (core/ort-utils/ort-utils.cpp, v0.1.6), so check it
    // again when upgrading.
    // SAFETY: both strings are valid. Call this before starting other threads.
    unsafe { _putenv_s(c"MOONSHINE_ORT_SINGLE_THREAD".as_ptr(), c"1".as_ptr()) };
}

/// The loaded speech model.
pub struct Model {
    handle: i32,
    // The library reuses its result memory on every call, so two threads must never share a
    // Model. `Cell` makes the compiler enforce that, while still allowing a move to a thread.
    _one_thread_at_a_time: PhantomData<Cell<()>>,
}

impl Model {
    /// dir: folder holding the model files; settings: extra Moonshine options as (name, value),
    /// empty for the defaults. Returns the loaded model, or the reason it failed.
    pub fn load(dir: &Path, size: Size, settings: &[(String, String)]) -> Result<Self, String> {
        let dir = dir.to_str().ok_or("model path is not valid UTF-8")?;
        let dir = CString::new(dir).map_err(|e| e.to_string())?;
        // By default every line carries its audio, which would grow for the whole meeting.
        let mut texts = vec![(c"return_audio_data".to_owned(), c"false".to_owned())];
        for (name, value) in settings {
            let text = |s: &str| CString::new(s).map_err(|e| e.to_string());
            texts.push((text(name)?, text(value)?));
        }
        let options: Vec<RawOption> = texts
            .iter()
            .map(|(name, value)| RawOption { name: name.as_ptr(), value: value.as_ptr() })
            .collect();
        // SAFETY: all pointers stay valid during the call.
        let handle = check(unsafe {
            moonshine_load_transcriber_from_files(
                dir.as_ptr(),
                size as u32,
                options.as_ptr(),
                options.len() as u64,
                HEADER_VERSION,
            )
        })?;
        Ok(Self { handle, _one_thread_at_a_time: PhantomData })
    }

    /// Returns a new, started stream. Use one per audio source so their words never mix.
    pub fn stream(&self) -> Result<Stream<'_>, String> {
        // SAFETY: self.handle is a live model.
        let handle = check(unsafe { moonshine_create_stream(self.handle, 0) })?;
        let stream = Stream { model: self, handle, finished: 0 };
        check(unsafe { moonshine_start_stream(self.handle, handle) })?;
        Ok(stream)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: streams borrow the model, so none can still exist here.
        unsafe { moonshine_free_transcriber(self.handle) }
    }
}

/// One piece of speech. Times are seconds since the stream started.
#[derive(Debug, Clone)]
pub struct Line {
    pub text: String,
    pub start: f32,
    pub duration: f32,
    /// True once the text will never change again.
    pub is_final: bool,
}

/// One audio source being transcribed.
pub struct Stream<'m> {
    model: &'m Model,
    handle: i32,
    finished: usize,
}

impl Stream<'_> {
    /// samples: mono audio between -1 and 1. Only stores it, so this is quick.
    pub fn add_audio(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        // SAFETY: the library copies the samples before returning.
        check(unsafe {
            moonshine_transcribe_add_audio_to_stream(
                self.model.handle,
                self.handle,
                samples.as_ptr(),
                samples.len() as u64,
                sample_rate as i32,
                0,
            )
        })?;
        Ok(())
    }

    /// Runs the model on the stored audio (slow). Returns lines not yet reported as final:
    /// newly final ones, plus at most one that is still changing.
    pub fn transcribe(&mut self) -> Result<Vec<Line>, String> {
        let mut raw: *const RawTranscript = std::ptr::null();
        // SAFETY: the result is valid until the next call on this model. We copy it all below,
        // and Model cannot be shared between threads, so no other call can happen meanwhile.
        check(unsafe {
            moonshine_transcribe_stream(self.model.handle, self.handle, 0, &mut raw)
        })?;
        let raw_lines = unsafe {
            match raw.as_ref() {
                Some(t) if !t.lines.is_null() => {
                    std::slice::from_raw_parts(t.lines, t.line_count as usize)
                }
                _ => &[],
            }
        };
        // The library always returns every line since the start; skip the ones already reported.
        let lines: Vec<Line> = raw_lines
            .iter()
            .skip(self.finished)
            .map(|line| Line {
                text: if line.text.is_null() {
                    String::new()
                } else {
                    // SAFETY: a non-null text ends with a zero byte, as C strings do.
                    unsafe { CStr::from_ptr(line.text) }.to_string_lossy().trim().to_owned()
                },
                start: line.start_time,
                duration: line.duration,
                is_final: line.is_complete != 0,
            })
            .collect();
        self.finished += lines.iter().take_while(|l| l.is_final).count();
        Ok(lines)
    }

    /// Ends the stream. Returns the remaining lines, all final.
    pub fn finish(mut self) -> Result<Vec<Line>, String> {
        // SAFETY: both handles are live.
        check(unsafe { moonshine_stop_stream(self.model.handle, self.handle) })?;
        self.transcribe()
    }
}

impl Drop for Stream<'_> {
    fn drop(&mut self) {
        // SAFETY: the stream is freed once, while its model is still alive.
        unsafe { moonshine_free_stream(self.model.handle, self.handle) };
    }
}
