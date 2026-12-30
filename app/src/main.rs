//! The window and tray icon. The recording lives here, not in the page, so the window can be
//! closed (which frees its memory) while the transcript keeps growing.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use meeting_transcriber::capture::{Capture, Levels, Source};
use meeting_transcriber::engine::{self, Command, Event};
use meeting_transcriber::moonshine::{Model, Size};
use meeting_transcriber::transcript::Transcript;
use serde::Serialize;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{include_image, AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder};

const TRAY: &str = "tray";

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Idle,
    Loading,
    Recording,
    Stopping,
}

#[derive(Clone, Serialize)]
struct Line {
    /// Position in the transcript. None while the text can still change.
    id: Option<usize>,
    source: Source,
    start: f64,
    text: String,
}

#[derive(Clone, Serialize)]
struct Problem {
    source: Source,
    message: Option<String>,
}

/// Everything the page needs to draw itself, also after it was closed and opened again.
#[derive(Clone, Default, Serialize)]
struct View {
    phase: Phase,
    sound: bool,
    mic: bool,
    /// How long the recording has been running.
    seconds: f64,
    lines: Vec<Line>,
    problems: Vec<Problem>,
    /// Why the last recording failed.
    error: Option<String>,
    #[serde(skip)]
    began: Option<Instant>,
}

struct Worker {
    commands: Sender<Command>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
struct Recorder {
    view: Mutex<View>,
    worker: Mutex<Option<Worker>>,
    levels: Arc<Levels>,
}

// Returns the folder that holds `models`: the program's own folder, or one above it.
fn home() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let found = exe.ancestors().find(|dir| dir.join("models").is_dir());
    found.map(PathBuf::from).ok_or("The models folder is missing. It belongs next to the app.".into())
}

// Returns where transcripts are saved: "Meeting Transcriber" in the user's home folder.
// Not in Documents: OneDrive often uploads that folder, and transcripts must stay on this computer.
fn transcripts(app: &AppHandle) -> Result<PathBuf, String> {
    let home = app.path().home_dir();
    home.map(|dir| dir.join("Meeting Transcriber")).map_err(|e| e.to_string())
}

/// Returns the current state, for a page that has just opened.
#[tauri::command]
fn view(recorder: State<Recorder>) -> View {
    let mut view = recorder.view.lock().unwrap().clone();
    view.seconds = view.began.map_or(0.0, |t| t.elapsed().as_secs_f64());
    view
}

/// Returns how loud (sound, mic) were since the last call, from 0 to 1.
#[tauri::command]
fn levels(recorder: State<Recorder>) -> (f32, f32) {
    (recorder.levels.take(Source::Sound), recorder.levels.take(Source::Mic))
}

/// sound, mic: which sources start switched on. Does nothing when already recording.
#[tauri::command]
fn start(app: AppHandle, recorder: State<Recorder>, sound: bool, mic: bool) {
    let mut worker = recorder.worker.lock().unwrap();
    {
        let mut view = recorder.view.lock().unwrap();
        if view.phase != Phase::Idle {
            return;
        }
        *view = View { phase: Phase::Loading, sound, mic, ..View::default() };
    }
    show_phase(&app);
    let (commands, receiver) = mpsc::channel();
    let thread = thread::spawn(move || {
        // Whatever goes wrong, never leave the app saying "recording" when it is not.
        let result = catch_unwind(AssertUnwindSafe(|| record(&app, sound, mic, &receiver)))
            .unwrap_or_else(|_| Err("Recording stopped because of an internal error.".into()));
        let recorder = app.state::<Recorder>();
        {
            let mut view = recorder.view.lock().unwrap_or_else(|broken| broken.into_inner());
            view.phase = Phase::Idle;
            view.began = None;
            view.problems.clear();
            view.error = result.err();
        }
        show_phase(&app);
    });
    *worker = Some(Worker { commands, thread });
}

// sound, mic: which sources start switched on. Records until told to stop.
// Returns Err with a message for the user.
fn record(
    app: &AppHandle,
    sound: bool,
    mic: bool,
    commands: &Receiver<Command>,
) -> Result<(), String> {
    let recorder = app.state::<Recorder>();
    // Record at once. The buffers hold the first words while the model is still loading.
    let began = Instant::now();
    let running = [(Source::Sound, sound), (Source::Mic, mic)]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(source, _)| Capture::start(source, recorder.levels.clone()))
        .collect();
    let home = home()?;
    let size = Size::Medium;
    let model = Model::load(&home.join(size.folder()), size, &[])?;
    let folder = transcripts(app)?;
    let mut transcript = Transcript::create(&folder)
        .map_err(|e| format!("The transcript file could not be created: {e}"))?;
    {
        let mut view = recorder.view.lock().unwrap();
        // Stop may already have been pressed while the model was loading.
        if view.phase == Phase::Loading {
            view.phase = Phase::Recording;
        }
        view.began = Some(began);
    }
    show_phase(app);

    let mut not_saved = None;
    engine::run(&model, began, running, commands, &recorder.levels, &mut |event| match event {
        Event::Text { source, start, text, is_final } => {
            let mut line = Line { id: None, source, start, text };
            if is_final {
                if let Err(error) = transcript.add(source, start, &line.text) {
                    not_saved.get_or_insert(error);
                }
                let mut view = recorder.view.lock().unwrap();
                line.id = Some(view.lines.len());
                view.lines.push(line.clone());
            }
            let _ = app.emit("line", line);
        }
        Event::Fresh => {
            match Transcript::create(&folder) {
                Ok(new) => transcript = new,
                // Keep writing to the old file rather than losing text.
                Err(error) => {
                    not_saved.get_or_insert(error);
                }
            }
            clear(app, Some(Instant::now()));
        }
        Event::Problem { source, message } => show_problem(app, Problem { source, message }),
        Event::Lost { source, seconds } => {
            let message = Some(format!("{seconds:.0} s was missed because the computer is busy."));
            show_problem(app, Problem { source, message });
        }
    })?;
    match not_saved {
        Some(error) => Err(format!("Some lines were not saved to the file: {error}")),
        None => Ok(()),
    }
}

/// Switches a source on or off, also while recording.
#[tauri::command]
fn switch(recorder: State<Recorder>, source: Source, on: bool) {
    let worker = recorder.worker.lock().unwrap();
    let mut view = recorder.view.lock().unwrap();
    match source {
        Source::Sound => view.sound = on,
        Source::Mic => view.mic = on,
    }
    view.problems.retain(|p| p.source != source);
    if let Some(worker) = worker.as_ref() {
        let _ = worker.commands.send(Command::Switch(source, on));
    }
}

/// Clears the page for a new transcript. Files already saved are kept. While recording, the
/// last words go to the old file first, and recording continues into a new one.
#[tauri::command]
fn fresh(app: AppHandle, recorder: State<Recorder>) {
    let worker = recorder.worker.lock().unwrap();
    let phase = recorder.view.lock().unwrap().phase;
    match (phase, worker.as_ref()) {
        (Phase::Idle, _) => clear(&app, None),
        (_, Some(worker)) => {
            let _ = worker.commands.send(Command::Fresh);
        }
        _ => {}
    }
}

// began: time zero of the new transcript, or None when not recording.
fn clear(app: &AppHandle, began: Option<Instant>) {
    {
        let recorder = app.state::<Recorder>();
        let mut view = recorder.view.lock().unwrap();
        view.lines.clear();
        view.error = None;
        view.began = began;
    }
    let _ = app.emit("fresh", ());
    show_phase(app);
}

/// Asks the recording to stop. The page hears "idle" once the last words are saved.
#[tauri::command]
fn stop(app: AppHandle, recorder: State<Recorder>) {
    if let Some(worker) = recorder.worker.lock().unwrap().as_ref() {
        let _ = worker.commands.send(Command::Stop);
    }
    {
        let mut view = recorder.view.lock().unwrap();
        if view.phase == Phase::Idle {
            return;
        }
        view.phase = Phase::Stopping;
    }
    show_phase(&app);
}

/// Opens the folder with saved transcripts in File Explorer.
#[tauri::command]
fn open_folder(app: AppHandle) -> Result<(), String> {
    let folder = transcripts(&app)?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer").arg(folder).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

// Remembers a source's problem, or that it is solved, and tells the page.
fn show_problem(app: &AppHandle, problem: Problem) {
    let recorder = app.state::<Recorder>();
    let mut view = recorder.view.lock().unwrap();
    view.problems.retain(|p| p.source != problem.source);
    if problem.message.is_some() {
        view.problems.push(problem.clone());
    }
    let _ = app.emit("problem", problem);
}

// Tells the page and the tray icon that the phase changed.
fn show_phase(app: &AppHandle) {
    let mut now = view(app.state());
    now.lines.clear(); // The page already has them.
    let recording = now.phase != Phase::Idle;
    let _ = app.emit("phase", now);
    if let Some(tray) = app.tray_by_id(TRAY) {
        let icon = if recording {
            include_image!("icons/tray-recording.png")
        } else {
            include_image!("icons/tray.png")
        };
        let _ = tray.set_icon(Some(icon));
        let text = if recording { "Meeting Transcriber: recording" } else { "Meeting Transcriber" };
        let _ = tray.set_tooltip(Some(text));
    }
}

// Brings the window to the front, creating it again if it was closed.
fn open_window(app: &AppHandle) {
    let app = app.clone();
    // Tauri can freeze on Windows when a window is created inside an event handler.
    thread::spawn(move || {
        let window = app.get_webview_window("main").or_else(|| {
            WebviewWindowBuilder::from_config(&app, &app.config().app.windows[0]).ok()?.build().ok()
        });
        if let Some(window) = window {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    });
}

// Saves the last words, then closes the app.
fn quit(app: &AppHandle) {
    let app = app.clone();
    // Waiting here on the main thread would block the worker, which needs it for the tray icon.
    thread::spawn(move || {
        let worker = app.state::<Recorder>().worker.lock().unwrap().take();
        if let Some(worker) = worker {
            let _ = worker.commands.send(Command::Stop);
            let _ = worker.thread.join();
        }
        app.exit(0);
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_window(app)))
        .manage(Recorder::default())
        .invoke_handler(tauri::generate_handler![view, levels, start, switch, fresh, stop, open_folder])
        .setup(|app| {
            let menu = Menu::with_items(
                app,
                &[
                    &MenuItem::with_id(app, "open", "Open", true, None::<&str>)?,
                    &MenuItem::with_id(app, "stop", "Stop recording", true, None::<&str>)?,
                    &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
                ],
            )?;
            TrayIconBuilder::with_id(TRAY)
                .icon(include_image!("icons/tray.png"))
                .tooltip("Meeting Transcriber")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => open_window(app),
                    "stop" => stop(app.clone(), app.state()),
                    "quit" => quit(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        open_window(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app window could not start")
        .run(|app, event| {
            // Closing the window while recording keeps going in the tray. Otherwise it quits.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                if app.state::<Recorder>().view.lock().unwrap().phase != Phase::Idle {
                    api.prevent_exit();
                }
            }
        });
}
