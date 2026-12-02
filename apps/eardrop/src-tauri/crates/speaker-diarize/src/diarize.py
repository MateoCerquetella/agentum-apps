#!/usr/bin/env python3
"""Speaker diarization for Eardrop on Linux, using sherpa-onnx.

The Rust sidecar invokes this with a 16 kHz mono WAV and prints one JSON array
of {start, end, speaker} turns on stdout. With --voices-out it also writes each
voice's fingerprint, which Eardrop matches against the people the user has
named. --embed instead fingerprints chosen stretches of a recording: the turns
the user just named, for the voice memory.

sherpa-onnx finds the turns. Its own clustering is complete linkage, which keeps
a voice apart whenever one of its turns sounds a little off, so an hour-long
meeting came back as hundreds of speakers. Here every turn is embedded with
WeSpeaker ResNet34 (the embedding pyannote's community-1 uses) and the turns are
grouped with average linkage instead.
"""

from __future__ import annotations

import argparse
import json
import os
import wave

import numpy as np
import sherpa_onnx

RATE = 16000
SEGMENTATION = "sherpa-onnx-pyannote-segmentation-3-0/model.onnx"
EMBEDDING = "models/wespeaker_en_voxceleb_resnet34_LM.onnx"
# Shorter turns embed too noisily to vote; they join the closest voice after.
MIN_VOTING_SECONDS = 1.0
# A voice with less than this share of the stream's voting speech (turns of a
# second or more) is a fragment, not a person: a cough, crosstalk, or a few
# turns of someone already found that embedded a little off. It joins the
# closest voice. At least MIN_VOICE_SECONDS, so a short call keeps a person's
# few seconds; at most MAX_VOICE_FLOOR, because a real person who mostly
# answers in short turns can vote with under half a minute (26 s and 31 s on
# the two calls below, where every fragment was under 10 s). Not applied when
# the speaker count is set.
MIN_VOICE_SHARE = 0.03
MIN_VOICE_SECONDS = 5.0
MAX_VOICE_FLOOR = 15.0
# Eardrop's stored threshold is calibrated for the Mac engine; this diarizer
# compares average cosine similarity between groups of turns and wants a
# higher bar. Measured on two real calls' system audio: at 0.50 a 4-person
# call (3 remote) came back as 1 remote voice, because two people over call
# audio score about 0.58 against each other. At 0.65, with the floor above,
# that call gives its 3 remote voices and a 66-minute 2-person call stays at 2
# (0.70 split the second call into 3). The stored value still moves it the
# same way: higher keeps more voices apart.
THRESHOLD_OFFSET = 0.15
# sherpa-onnx runs on one thread unless told otherwise; an hour of meeting took
# six minutes a stream that way.
THREADS = max(1, min(8, (os.cpu_count() or 2) // 2))
# sherpa-onnx's offline diarizer holds the whole stream's segmentation state and
# embeddings in memory: a 68-minute call peaked at 7.8 GB and was OOM-killed
# mid-pass, which left the take unlabelled. Ten-minute windows bound the peak;
# the turns are embedded and clustered globally afterwards, so a voice keeps one
# label across window boundaries.
WINDOW_SECONDS = 600


def find_turns(audio: np.ndarray, base: str) -> list[tuple[float, float]]:
    config = sherpa_onnx.OfflineSpeakerDiarizationConfig(
        segmentation=sherpa_onnx.OfflineSpeakerSegmentationModelConfig(
            pyannote=sherpa_onnx.OfflineSpeakerSegmentationPyannoteModelConfig(
                model=f"{base}/{SEGMENTATION}",
                window_shift_ratio=0.1,
            ),
            num_threads=THREADS,
        ),
        embedding=sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=f"{base}/{EMBEDDING}", num_threads=THREADS),
        # Keep every turn apart; the grouping happens below.
        clustering=sherpa_onnx.FastClusteringConfig(num_clusters=-1, threshold=0.01),
        min_duration_on=0.3,
        min_duration_off=0.5,
    )
    if not config.validate():
        raise RuntimeError("invalid diarization model configuration")
    result = sherpa_onnx.OfflineSpeakerDiarization(config).process(audio)
    return [(float(t.start), float(t.end)) for t in result.sort_by_start_time()]


def find_turns_windowed(audio: np.ndarray, base: str) -> list[tuple[float, float]]:
    """`find_turns` over WINDOW_SECONDS slices, with times in whole-stream
    coordinates. Segmentation is per window; clustering happens once over every
    turn afterwards, so labels stay consistent. The window edges cut a turn now
    and then, which costs one short turn in ten minutes rather than the memory
    of the whole call."""
    total = len(audio) / RATE
    if total <= WINDOW_SECONDS:
        return find_turns(audio, base)
    turns: list[tuple[float, float]] = []
    start = 0.0
    while start < total:
        end = min(start + WINDOW_SECONDS, total)
        piece = audio[int(start * RATE) : int(end * RATE)]
        turns.extend((s + start, e + start) for s, e in find_turns(piece, base))
        start = end
    return turns


def embed(audio: np.ndarray, turns: list[tuple[float, float]], base: str) -> np.ndarray:
    extractor = sherpa_onnx.SpeakerEmbeddingExtractor(
        sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=f"{base}/{EMBEDDING}", num_threads=THREADS)
    )
    rows = []
    for start, end in turns:
        stream = extractor.create_stream()
        stream.accept_waveform(sample_rate=RATE, waveform=audio[int(start * RATE) : int(end * RATE)])
        stream.input_finished()
        row = np.asarray(extractor.compute(stream), dtype=np.float64)
        rows.append(row / (np.linalg.norm(row) or 1.0))
    return np.array(rows).reshape(len(turns), -1)


def average_linkage(embeddings: np.ndarray, threshold: float, speakers: int) -> list[list[int]]:
    """Merges the two closest groups while their average cosine similarity is at
    least `threshold`, or until `speakers` groups remain when that is set."""
    sim = embeddings @ embeddings.T
    np.fill_diagonal(sim, -np.inf)
    sizes = np.ones(len(embeddings))
    groups = {i: [i] for i in range(len(embeddings))}
    while len(groups) > max(speakers, 1):
        i, j = np.unravel_index(np.argmax(sim), sim.shape)
        if speakers <= 0 and sim[i, j] < threshold:
            break
        merged = (sizes[i] * sim[i] + sizes[j] * sim[j]) / (sizes[i] + sizes[j])
        sim[i, :] = merged
        sim[:, i] = merged
        sim[j, :] = -np.inf
        sim[:, j] = -np.inf
        sim[i, i] = -np.inf
        sizes[i] += sizes[j]
        groups[i] += groups.pop(j)
    return list(groups.values())


def label_turns(turns, embeddings, threshold: float, speakers: int) -> list[int]:
    length = [end - start for start, end in turns]
    voting = [k for k, d in enumerate(length) if d >= MIN_VOTING_SECONDS] or list(range(len(turns)))
    groups = [[voting[k] for k in g] for g in average_linkage(embeddings[voting], threshold, speakers)]
    if speakers <= 0:
        talk = [sum(length[k] for k in g) for g in groups]
        floor = max(MIN_VOICE_SECONDS, min(MAX_VOICE_FLOOR, MIN_VOICE_SHARE * sum(talk)))
        kept = [g for g, t in zip(groups, talk) if t >= floor] or [groups[int(np.argmax(talk))]]
        groups = kept
    centroids = np.array([embeddings[g].mean(axis=0) for g in groups])
    centroids /= np.linalg.norm(centroids, axis=1, keepdims=True)
    label = {k: n for n, g in enumerate(groups) for k in g}
    # Short turns and turns of a dropped voice go to the closest voice.
    for k in range(len(turns)):
        if k not in label:
            label[k] = int(np.argmax(centroids @ embeddings[k]))
    # Number voices in the order they first speak.
    order: dict[int, int] = {}
    for k in range(len(turns)):
        order.setdefault(label[k], len(order))
    return [order[label[k]] for k in range(len(turns))]


def fingerprint(turns, embeddings: np.ndarray) -> dict:
    """One voice's fingerprint: the talk-weighted mean of its turns'
    embeddings, from the turns long enough to vote when it has any, so a
    stray cough doesn't pull it."""
    length = np.array([end - start for start, end in turns])
    voting = length >= MIN_VOTING_SECONDS
    if not voting.any():
        voting[:] = True
    mean = (embeddings[voting] * length[voting, None]).sum(axis=0)
    mean /= np.linalg.norm(mean) or 1.0
    return {"embedding": [round(float(x), 6) for x in mean], "seconds": round(float(length.sum()), 2)}


def voiceprints(turns, embeddings: np.ndarray, labels: list[int]) -> dict[str, dict]:
    """Each voice's fingerprint, keyed by its label."""
    out = {}
    for voice in sorted(set(labels)):
        members = [k for k, label in enumerate(labels) if label == voice]
        out[str(voice)] = fingerprint([turns[k] for k in members], embeddings[members])
    return out


def read_wav(path: str) -> np.ndarray:
    with wave.open(path, "rb") as wav:
        if wav.getframerate() != RATE or wav.getnchannels() != 1 or wav.getsampwidth() != 2:
            raise ValueError("expected 16 kHz mono 16-bit WAV")
        audio = np.frombuffer(wav.readframes(wav.getnframes()), dtype=np.int16)
    return audio.astype(np.float32) / 32768.0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--wav", required=True)
    parser.add_argument("--base", required=True)
    parser.add_argument("--num-speakers", type=int, default=-1)
    # Eardrop's community1 threshold: higher keeps more voices apart.
    parser.add_argument("--threshold", type=float, default=0.5)
    parser.add_argument("--voices-out")
    # Fingerprint these stretches ([[start_s, end_s], ...] in a JSON file) instead of diarizing.
    parser.add_argument("--embed-spans")
    args = parser.parse_args()
    audio = read_wav(args.wav)

    if args.embed_spans:
        with open(args.embed_spans) as f:
            spans = [(float(a), float(b)) for a, b in json.load(f)]
        end = len(audio) / RATE
        spans = [(max(0.0, a), min(b, end)) for a, b in spans if min(b, end) - max(0.0, a) >= 0.3]
        print(json.dumps(fingerprint(spans, embed(audio, spans, args.base)) if spans else None))
        return 0

    turns = find_turns_windowed(audio, args.base)
    embeddings = embed(audio, turns, args.base) if turns else np.zeros((0, 0))
    labels = label_turns(turns, embeddings, args.threshold + THRESHOLD_OFFSET, args.num_speakers) if turns else []
    if args.voices_out:
        with open(args.voices_out, "w") as f:
            json.dump(voiceprints(turns, embeddings, labels), f)
    print(json.dumps([
        {"start": round(start, 3), "end": round(end, 3), "speaker": speaker}
        for (start, end), speaker in zip(turns, labels)
    ]))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
