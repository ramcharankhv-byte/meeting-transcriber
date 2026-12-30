const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const NAMES = { sound: "Sound", mic: "Mic" };
const SILENT = 0.0005;

let phase = "idle";
let startedAt = 0;
let shown = 0; // finished lines on the page
let lastSource = null;
const waiting = new Map(); // finished lines that arrived before their turn, by id
let error = null;
const on = { sound: true, mic: false };
const problems = { sound: null, mic: null };
let micHeardAt = 0;

// seconds: time since recording began. Returns "mm:ss", or "h:mm:ss" after an hour.
function clock(seconds) {
  const s = Math.floor(seconds);
  const two = (n) => String(n).padStart(2, "0");
  const hours = s >= 3600 ? `${Math.floor(s / 3600)}:` : "";
  return `${hours}${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}

// Draws the status, buttons and note from the variables above.
function draw() {
  const active = phase !== "idle";
  document.body.classList.toggle("recording", active);
  $("phase").textContent = {
    idle: "Not recording",
    loading: "Recording, getting ready",
    recording: "Recording",
    stopping: "Saving",
  }[phase];
  $("clock").hidden = phase !== "recording";
  $("main-button").textContent = active ? "Stop" : "Start recording";
  $("main-button").disabled = phase === "stopping" || (!active && !on.sound && !on.mic);
  for (const source of ["sound", "mic"]) {
    $(source).setAttribute("aria-checked", on[source]);
    if (!active || !on[source]) $(source).style.setProperty("--level", 0);
  }
  // Nothing to clear yet, or the last words are still being saved.
  $("fresh").disabled = phase === "stopping" || (!active && shown === 0 && !error);
  $("empty").hidden = active || shown > 0;

  const micSilent = phase === "recording" && on.mic && Date.now() - micHeardAt > 8000;
  const bad =
    error ||
    (problems.sound && `Sound: ${problems.sound}`) ||
    (problems.mic && `Mic: ${problems.mic}`) ||
    (micSilent && "The mic is silent. If you are speaking, check that it is not muted in Windows.");
  const tip =
    (!on.sound && !on.mic && "Switch on sound or mic to record something.") ||
    (on.sound && on.mic && "Wear earphones, so the mic does not hear the meeting a second time.");
  $("note").textContent = bad || tip || "";
  $("note").hidden = !(bad || tip);
  $("note").classList.toggle("bad", Boolean(bad));
}

// Returns a list item for one line. Text is never treated as HTML.
function item(line, showName) {
  const li = document.createElement("li");
  li.className = line.source + (showName ? " first" : "");
  li.dataset.name = NAMES[line.source];
  const time = document.createElement("time");
  time.textContent = clock(line.start);
  const text = document.createElement("span");
  text.textContent = line.text;
  li.append(time, text);
  return li;
}

// Removes the whole transcript from the page.
function clearPage() {
  $("lines").replaceChildren();
  $("partial").replaceChildren();
  waiting.clear();
  shown = 0;
  lastSource = null;
}

// line.id: its position when finished, or null while it is still being spoken.
function addLine(line) {
  const box = $("scroll");
  const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
  $("partial").querySelector(`.${line.source}`)?.remove();
  if (line.id === null) {
    $("partial").append(item(line, false));
  } else if (line.id >= shown) {
    // A lower id is already on the page. A higher one arrived while the page was still opening.
    waiting.set(line.id, line);
    for (let next; (next = waiting.get(shown)); shown += 1) {
      waiting.delete(shown);
      $("lines").append(item(next, next.source !== lastSource));
      lastSource = next.source;
    }
  }
  if (atEnd) box.scrollTop = box.scrollHeight; // Do not pull the reader away from older text.
}

// view: the state from Rust, with lines only when the page has just opened.
function show(view) {
  if (view.phase === "loading") clearPage();
  if (view.phase === "recording" && phase !== "recording") micHeardAt = Date.now();
  if (view.phase === "idle") $("partial").replaceChildren();
  phase = view.phase;
  error = view.error;
  startedAt = Date.now() - view.seconds * 1000;
  if (phase !== "idle") {
    on.sound = view.sound;
    on.mic = view.mic;
  }
  problems.sound = problems.mic = null;
  for (const p of view.problems) problems[p.source] = p.message;
  view.lines.forEach(addLine);
  draw();
}

// Flips one switch, remembers it for next time, and tells a running recording.
function flip(source) {
  on[source] = !on[source];
  localStorage.setItem("sources", JSON.stringify(on));
  problems[source] = null;
  if (source === "mic") micHeardAt = Date.now();
  if (phase !== "idle") invoke("switch", { source, on: on[source] });
  draw();
}

// Moves the meters and the clock. Runs only while the window is open.
async function tick() {
  if (phase !== "recording") return;
  $("clock").textContent = clock((Date.now() - startedAt) / 1000);
  const [sound, mic] = await invoke("levels");
  if (mic > SILENT) micHeardAt = Date.now();
  // The square root makes quiet speech visible.
  $("sound").style.setProperty("--level", on.sound ? Math.sqrt(sound) : 0);
  $("mic").style.setProperty("--level", on.mic ? Math.sqrt(mic) : 0);
  draw();
}

$("sound").onclick = () => flip("sound");
$("mic").onclick = () => flip("mic");
$("fresh").onclick = () => invoke("fresh");
$("folder").onclick = () => invoke("open_folder").catch((e) => { error = e; draw(); });
$("main-button").onclick = () => (phase === "idle" ? invoke("start", on) : invoke("stop"));

(async () => {
  try {
    Object.assign(on, JSON.parse(localStorage.getItem("sources")));
  } catch { /* Damaged settings: keep the defaults. */ }
  // Listen first, then ask for the state, so no line can fall in between.
  await listen("line", (e) => addLine(e.payload));
  await listen("fresh", clearPage);
  await listen("problem", (e) => { problems[e.payload.source] = e.payload.message; draw(); });
  await listen("phase", (e) => show(e.payload));
  show(await invoke("view"));
  setInterval(tick, 100);
})();
