# Meeting Transcriber

Live text from anything your computer plays, and from your microphone. It works with meetings,
videos and calls in any app. Everything happens on your computer: no account, no cloud, no fees.

<img src="docs/window.png" width="380" alt="The app window: two switches, Record sound and Record mic, above a live transcript">

## Install

You need a 64-bit Windows 11 computer. English speech only.

1. **[Download the installer](https://github.com/ramcharankhv-byte/meeting-transcriber/releases/latest)**
   (under Assets, the file ending in `setup.exe`, about 250 MB).
2. Open it. Windows may say **"Windows protected your PC"**, because this free app is not
   registered with Microsoft. Choose **More info**, then **Run anyway**.
3. Follow the steps, then open **Meeting Transcriber** from the Start menu.

The speech model is included, so the app works without internet from then on.

## Use it

1. Choose what to record:
   - **Record sound**: everything the computer plays, from every app
   - **Record mic**: your own voice
2. Press **Start recording**. The words appear as people speak: green for sound, pink for your mic.
3. Press **Stop** when you are done. **Open transcripts** shows the saved text.

| | |
|---|---|
| **↻ Start fresh** | Clears the page and begins a new file. Earlier files are kept. |
| **Close the window while recording** | Recording continues. A pink dot marks the icon near the clock; click it to reopen. |
| **Where files are saved** | `C:\Users\<your name>\Meeting Transcriber` |

## Good to know

- **Ask first.** Tell everyone in a meeting before you record. In many places the law requires it.
- **Wear earphones when the mic is on.** Otherwise it hears the meeting a second time.
- **It records everything the computer plays**, including notifications and other videos. Sounds that
  play at the same time are mixed, which makes the text less accurate.
- **Expect some mistakes**, mostly with names, strong accents, music, and people talking at once.
- **Speech in other languages** becomes wrong English text.
- It uses about 500 to 650 MB of memory while recording. Memory in recordings longer than a few
  minutes, and computers with 8 GB, have not been tested yet.

## Privacy

Audio is turned into text in memory and never saved. The text is saved only on your computer, outside
Documents, because OneDrive often uploads that folder. The app
has no code that sends anything anywhere. Its window is drawn by WebView2, which is part of Windows and
follows your Windows privacy settings. The installer contacts Microsoft only if your computer is
missing WebView2.

## If something is wrong

| Problem | Try this |
|---|---|
| "The mic is silent" | Check that the mic is not muted, and that it is the default input in Windows sound settings. |
| No text from the computer's sound | Check that **Record sound** is on and its box fills with green as sound plays. |
| Start recording is greyed out | Switch on sound or mic first. |
| Anything else | [Open an issue](https://github.com/ramcharankhv-byte/meeting-transcriber/issues) and say what happened. Do not paste private transcripts. |

To remove the app: Windows Settings, Apps, Installed apps, Meeting Transcriber, Uninstall.
Your transcripts are kept.

## Build it yourself

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org), and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with
**Desktop development with C++**. In PowerShell:

```powershell
git clone https://github.com/ramcharankhv-byte/meeting-transcriber
cd meeting-transcriber
powershell -ExecutionPolicy Bypass -File tools\setup.ps1     # downloads the library and model
cargo run --release -p transcriber-app                       # builds and opens the app
powershell -ExecutionPolicy Bypass -File tools\release.ps1   # builds the installer
```

[PLAN.md](PLAN.md) explains the design, the measurements and what comes next.

## Credits and license

The code is under the [MIT License](LICENSE). Speech recognition is by
[Moonshine](https://github.com/moonshine-ai/moonshine) (MIT), and the window uses
[Tauri](https://tauri.app). All licenses are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
