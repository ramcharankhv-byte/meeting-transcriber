"""Writes THIRD-PARTY-NOTICES.txt: the licence of every part inside the installer.

Run from the project folder after changing a dependency: python tools/notices.py
"""
import collections
import json
import pathlib
import subprocess
import urllib.request

MOONSHINE = "https://raw.githubusercontent.com/moonshine-ai/moonshine/v0.1.6/"
OTHERS = {
    "Moonshine library and English speech models": MOONSHINE + "LICENSE",
    "cpp-annote (in Moonshine)": MOONSHINE + "core/cpp-annote/LICENSE",
    "Silero VAD (in Moonshine)": "https://raw.githubusercontent.com/snakers4/silero-vad/master/LICENSE",
    "ONNX Runtime": MOONSHINE + "core/third-party/onnxruntime/LICENSE.txt",
    "Eigen, source: https://gitlab.com/libeigen/eigen": MOONSHINE + "core/third-party/Eigen/COPYING.MPL2",
    "kaldi-native-fbank": MOONSHINE + "core/third-party/kaldi-native-fbank/LICENSE",
    "KISS FFT": MOONSHINE + "core/third-party/kissfft/COPYING",
    "utf8proc": MOONSHINE + "core/third-party/utf8proc/LICENSE.md",
    "UTF8-CPP": MOONSHINE + "core/third-party/utf-8/LICENSE.txt",
    "JSON for Modern C++": MOONSHINE + "core/third-party/nlohmann/LICENSE.MIT",
    # These Rust packages do not include their licence file.
    "brotli (BSD part)": "https://raw.githubusercontent.com/dropbox/rust-brotli/master/LICENSE.BSD-3-Clause",
    "brotli (MIT part)": "https://raw.githubusercontent.com/dropbox/rust-brotli/master/LICENSE.MIT",
    "brotli-decompressor": "https://raw.githubusercontent.com/dropbox/rust-brotli-decompressor/master/LICENSE",
    "alloc-no-stdlib and alloc-stdlib": "https://raw.githubusercontent.com/dropbox/rust-alloc-no-stdlib/master/LICENSE",
    "webview2-com": "https://raw.githubusercontent.com/wravery/webview2-rs/main/LICENSE",
}


# Returns {licence text: [names of the parts it covers]}.
def collect():
    texts = collections.defaultdict(list)
    for name, url in OTHERS.items():
        with urllib.request.urlopen(url, timeout=30) as reply:
            texts[reply.read().decode("utf-8").replace("\r\n", "\n").strip()].append(name)
    command = ["cargo", "metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"]
    packages = json.loads(subprocess.run(command, capture_output=True, check=True).stdout)["packages"]
    for p in packages:
        if not p["source"]:
            continue  # our own code
        name = f"{p['name']} {p['version']} ({p['license']}), source: {p['repository']}"
        folder = pathlib.Path(p["manifest_path"]).parent
        files = [f for f in sorted(folder.iterdir()) if f.is_file()
                 and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))]
        for f in files:
            texts[f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()].append(name)
        if not files:
            texts["No licence file is included in this package. Its licence is named here, and\n"
                  "the full text is under its project name in this file."].append(name)
    return texts


if __name__ == "__main__":
    line = "=" * 80
    parts = ["This program contains the open-source software below. Microsoft's Visual C++ runtime is\n"
             "also included, under Microsoft's redistribution terms."]
    for text, names in collect().items():
        parts.append(f"{line}\n" + "\n".join(names) + f"\n{line}\n\n{text}")
    pathlib.Path("THIRD-PARTY-NOTICES.txt").write_text("\n\n\n".join(parts) + "\n", "utf-8", newline="\n")
