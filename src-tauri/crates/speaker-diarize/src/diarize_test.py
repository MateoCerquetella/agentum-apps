"""Checks diarize.py's grouping on synthetic voices. Run with the diarization
venv's Python: `python diarize_test.py`."""

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from diarize import label_turns  # noqa: E402


def voice(axis: int, turns: int, seed: int) -> np.ndarray:
    rng = np.random.default_rng(seed)
    rows = np.eye(16)[axis] + 0.15 * rng.normal(size=(turns, 16))
    return rows / np.linalg.norm(rows, axis=1, keepdims=True)


# Two people alternating 2 s turns, then a 1.5 s cough that sounds like neither.
embeddings = np.vstack([voice(0, 10, 1), voice(1, 10, 2), voice(2, 1, 3)])
order = [k // 2 + (10 if k % 2 else 0) for k in range(20)] + [20]
embeddings = embeddings[order]
turns = [(k * 3.0, k * 3.0 + 2.0) for k in range(20)] + [(70.0, 71.5)]

labels = label_turns(turns, embeddings, 0.5, -1)
assert labels[:20] == [0, 1] * 10, labels
assert labels[20] in (0, 1), "a cough is not a third person"
assert len(set(label_turns(turns, embeddings, 0.5, 3))) == 3, "a set speaker count wins"
print("diarize grouping ok")

# A voice's fingerprint is its turns' talk-weighted mean, without the short ones.
from diarize import fingerprint, voiceprints  # noqa: E402

print_axis = np.eye(16)[0]
fp = fingerprint([(0.0, 3.0), (5.0, 5.4)], np.vstack([np.eye(16)[0], np.eye(16)[1]]))
assert np.allclose(fp["embedding"], print_axis), "a 0.4 s turn doesn't pull the fingerprint"
assert fp["seconds"] == 3.4
prints = voiceprints(turns, embeddings, labels)
assert set(prints) == {"0", "1"}
assert np.dot(prints["0"]["embedding"], np.eye(16)[0]) > 0.95 and np.dot(prints["1"]["embedding"], np.eye(16)[1]) > 0.95
print("diarize fingerprints ok")

# A third person who mostly listens still counts once they have said enough to
# vote (24 s beside two people's 200 s each, over the 3% floor), while a lone
# 1.5 s fragment that sounds like nobody joins the closest voice.
from diarize import THRESHOLD_OFFSET  # noqa: E402

talkers = np.vstack([voice(0, 20, 4), voice(1, 20, 5), voice(2, 3, 6), voice(3, 1, 7)])
spans = [(k * 12.0, k * 12.0 + 10.0) for k in range(40)] + [(500.0 + k * 10, 508.0 + k * 10) for k in range(3)] + [(600.0, 601.5)]
quiet = label_turns(spans, talkers, 0.5 + THRESHOLD_OFFSET, -1)
assert len(set(quiet)) == 3, quiet
assert len(set(quiet[40:43])) == 1 and quiet[40] not in quiet[:40], "the quiet person is their own voice"
assert quiet[43] in quiet[:43], "a fragment is not a fourth person"
print("quiet speaker ok")
