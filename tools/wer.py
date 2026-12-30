"""Word error rate against an AMI meeting transcript.

python tools/wer.py OUTPUT.tsv MEETING FROM_SECONDS TO_SECONDS
"""
import re
import sys
import xml.etree.ElementTree as ET
import zipfile

FILLERS = {"uh", "um", "mm", "hmm", "mhm", "mm-hmm", "uh-huh", "eh", "ah", "oh", "er"}


# text: raw transcript. Returns comparable words: lower case, no punctuation, no "um"/"uh".
def words(text):
    found = re.findall(r"[a-z0-9]+(?:['-][a-z0-9]+)*", text.lower().replace("\u2019", "'"))
    return [p for w in found if w not in FILLERS for p in w.split("-")]


# Returns (total, wrong, missing, extra) for the fewest changes that turn hyp into ref.
def errors(ref, hyp):
    row = [(j, 0, 0, j) for j in range(len(hyp) + 1)]
    for i, r in enumerate(ref, 1):
        diagonal, row[0] = row[0], (i, 0, i, 0)
        for j, h in enumerate(hyp, 1):
            t, w, m, e = diagonal
            wrong = (t + (r != h), w + (r != h), m, e)
            t, w, m, e = row[j]
            missing = (t + 1, w, m + 1, e)
            t, w, m, e = row[j - 1]
            extra = (t + 1, w, m, e + 1)
            diagonal, row[j] = row[j], min(wrong, missing, extra)
    return row[-1]


# Returns what all speakers said between two times, ordered by when each word started.
def reference(archive, meeting, start, end):
    said = []
    with zipfile.ZipFile(archive) as z:
        for name in z.namelist():
            if re.fullmatch(rf"words/{re.escape(meeting)}\.[A-Z]\.words\.xml", name):
                for w in ET.fromstring(z.read(name)).iter("w"):
                    if w.get("punc") != "true" and w.get("starttime"):
                        t = float(w.get("starttime"))
                        if start <= t < end:
                            said.append((t, w.text or ""))
    return words(" ".join(text for _, text in sorted(said)))


if __name__ == "__main__":
    assert errors("a b c d".split(), "a x c".split()) == (2, 1, 1, 0)
    assert words("Um, it\u2019s Well-known.") == ["it's", "well", "known"]
    path, meeting, start, end = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4])
    with open(path, encoding="utf-8") as f:
        hyp = words(" ".join(line.rstrip("\n").split("\t")[2] for line in f))
    ref = reference("testdata/ami_manual.zip", meeting, start, end)
    if not ref:
        sys.exit("no reference words found for that meeting and time range")
    total, wrong, missing, extra = errors(ref, hyp)
    print(f"WER {100 * total / len(ref):.1f}%: {wrong} wrong, {missing} missing, {extra} extra "
          f"({len(ref)} reference words, {len(hyp)} ours)")
