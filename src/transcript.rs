//! Saves finished lines to a text file as they arrive.

use crate::capture::Source;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub struct Transcript {
    file: File,
    pub path: PathBuf,
}

impl Transcript {
    /// Creates folder/<date and time>.txt, and the folder if needed. Never replaces a file: a
    /// second transcript within the same second gets "-2" in its name.
    pub fn create(folder: &Path) -> io::Result<Self> {
        // SAFETY: an all-zero SYSTEMTIME is valid, and Windows then fills it in.
        let mut t = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut t) };
        let name = format!(
            "{}-{:02}-{:02}_{:02}-{:02}-{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        fs::create_dir_all(folder)?;
        let mut path = folder.join(format!("{name}.txt"));
        let mut number = 2;
        loop {
            match File::create_new(&path) {
                Ok(file) => return Ok(Self { file, path }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    path = folder.join(format!("{name}-{number}.txt"));
                    number += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Adds one finished line. It is on its way to disk when this returns.
    pub fn add(&mut self, source: Source, start: f64, text: &str) -> io::Result<()> {
        writeln!(self.file, "{}", format_line(source, start, text))
    }
}

/// start: seconds since recording began. Returns, for example, "[01:05] Mic: hello".
pub fn format_line(source: Source, start: f64, text: &str) -> String {
    let start = start as u64;
    let hours = if start >= 3600 { format!("{}:", start / 3600) } else { String::new() };
    let name = match source {
        Source::Sound => "Sound",
        Source::Mic => "Mic",
    };
    format!("[{hours}{:02}:{:02}] {name}: {text}", start / 60 % 60, start % 60)
}
